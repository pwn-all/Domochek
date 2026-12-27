use super::Manifest;
use crate::hub::new_id;
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    ffi::CString,
    fs,
    io::{self, Cursor, Read},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Component, Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;

pub(super) fn valid_id(id: &str) -> bool {
    (2..=41).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(super) fn manifest(dir: &Path) -> Result<Manifest> {
    let p = dir.join("plugin.json");
    ensure!(p.symlink_metadata()?.is_file() && p.metadata()?.len() <= 65536, "Use a smaller plugin.json.");
    let mut m: Manifest = serde_json::from_slice(&fs::read(p)?).map_err(|_| anyhow::anyhow!("Check the fields in plugin.json."))?;
    ensure!(valid_id(&m.id) && m.api == 1 && !m.name.trim().is_empty() && !m.version.is_empty(), "Check the plugin ID, name, version and API.");
    m.permissions.sort();
    ensure!(
        m.permissions.windows(2).all(|p| p[0] != p[1])
            && m.permissions.iter().all(|p| matches!(p.as_str(), "network" | "events" | "notify" | "control")),
        "Check the plugin permissions."
    );
    let mut keys = HashSet::new();
    ensure!(
        m.settings.len() <= 64
            && m.settings
                .iter()
                .all(|s| !s.id.is_empty() && keys.insert(&s.id) && s.default.as_ref().is_none_or(|v| !v.is_array() && !v.is_object())),
        "Check the plugin settings."
    );
    let exe = m.command.first().context("Specify a plugin command.")?;
    ensure!(
        !exe.is_empty()
            && !exe.starts_with('-')
            && Path::new(exe).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            && m.command.iter().all(|s| !s.contains('\0')),
        "Use a relative executable or interpreter name."
    );
    Ok(m)
}

pub(super) struct Stage {
    path: PathBuf,
    pub manifest: Manifest,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

impl Stage {
    pub fn replace(&self, target: &Path) -> Result<()> {
        if !target.try_exists()? {
            fs::rename(&self.path, target)?;
        } else {
            // Linux can atomically exchange two nonempty directories on the same filesystem.
            let from = CString::new(self.path.as_os_str().as_bytes())?;
            let to = CString::new(target.as_os_str().as_bytes())?;
            // The number and not the name: the C library of Android 10 has no function for it.
            let swapped =
                unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_EXCHANGE) };
            if swapped != 0 {
                anyhow::bail!("Check available space and retry upgrading the plugin.");
            }
        }
        Ok(())
    }

    pub fn rollback(&self, target: &Path) -> Result<()> {
        if self.path.exists() { self.replace(target) } else { Ok(fs::rename(target, &self.path)?) }
    }
}

pub(super) fn unpack(root: &Path, bytes: Vec<u8>) -> Result<Stage> {
    fs::create_dir_all(root)?;
    let path = root.join(format!(".incoming-{}", new_id()));
    fs::create_dir(&path)?;
    let result = extract(&path, bytes);
    if result.is_err() {
        let _ = fs::remove_dir_all(&path);
    }
    let manifest = result.map_err(|_| anyhow::anyhow!("Check plugin.json and upload a safe zip with at most 2,000 entries and 50 MiB unpacked."))?;
    Ok(Stage { path, manifest })
}

fn extract(dir: &Path, bytes: Vec<u8>) -> Result<Manifest> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(archive.len() <= 2000, "Too many entries.");
    let mut left = 50 * 1024 * 1024u64;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        let name = f.name()?;
        ensure!(
            !f.is_symlink()
                && !name.contains(['\\', ':', '\0'])
                && name.len() <= 1024
                && name.split('/').count() <= 32
                && Path::new(&*name).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
            "Unsafe zip entry."
        );
        let path = dir.join(f.enclosed_name().context("Unsafe path.")?);
        if f.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        ensure!(f.size() <= left, "Package too large.");
        fs::create_dir_all(path.parent().context("Missing directory.")?)?;
        let mut out = fs::File::create_new(path)?;
        let written = io::copy(&mut (&mut f).take(left + 1), &mut out)?;
        ensure!(written <= left && written == f.size(), "Invalid file size.");
        left -= written;
        if f.unix_mode().unwrap_or_default() & 0o111 != 0 {
            out.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
    }
    manifest(dir)
}

/// Deletes a folder of a plugin, also when the plugin has locked parts of it.
pub(super) fn clear(path: &Path) -> io::Result<()> {
    fn open(dir: &Path) -> io::Result<()> {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        for one in fs::read_dir(dir)? {
            let one = one?;
            // The type of a link is that of the link: nothing outside is touched.
            if one.file_type()?.is_dir() {
                open(&one.path())?;
            }
        }
        Ok(())
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if !m.is_dir() => fs::remove_file(path),
        Ok(_) => open(path).and_then(|_| fs::remove_dir_all(path)),
    }
}

/// Is version `a` lower than `b`? Only the numbers count.
pub(super) fn older(a: &str, b: &str) -> bool {
    let numbers = |v: &str| v.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u64>().ok()).collect::<Vec<_>>();
    numbers(a) < numbers(b)
}

pub(super) const SANDBOX_ERROR: &str = if cfg!(target_os = "android") {
    "Plugins do not run on Android: there is no way to lock them in."
} else {
    "Install bubblewrap and enable user namespaces, or set DOMOCHEK_PLUGIN_SANDBOX=off only for trusted plugins."
};

pub(super) fn command(root: &Path, m: &Manifest, sandbox: bool) -> Result<(Command, PathBuf)> {
    let dir = root.join("plugins").join(&m.id).canonicalize()?;
    let data = root.join("plugins-data").join(&m.id);
    fs::create_dir_all(&data)?;
    ensure!(!data.symlink_metadata()?.is_symlink(), "Check the plugin data folder.");
    let data = data.canonicalize()?;
    let exe = &m.command[0];
    let local = exe.contains('/') || dir.join(exe).is_file();
    let (mut cmd, data) = if sandbox {
        let mut cmd = Command::new("/usr/bin/bwrap");
        cmd.args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            // Inside a user namespace of its own a program reaches parts of the kernel that are otherwise only for root.
            "--unshare-user",
            "--disable-userns",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "LANG",
            "C.UTF-8",
        ]);
        if m.permissions.iter().any(|p| p == "network") {
            cmd.arg("--share-net");
        }
        for path in ["/usr", "/bin", "/lib", "/lib64", "/lib32", "/etc/ssl", "/etc/resolv.conf", "/etc/hosts", "/etc/localtime", "/etc/nsswitch.conf"]
        {
            cmd.args(["--ro-bind-try", path, path]);
        }
        cmd.args(["--size", "67108864", "--tmpfs", "/tmp", "--proc", "/proc", "--dev", "/dev", "--ro-bind"])
            .arg(&dir)
            .args(["/plugin", "--bind"])
            .arg(data)
            .args(["/data", "--chdir", "/plugin", "--"])
            .arg(if local { Path::new("/plugin").join(exe) } else { PathBuf::from(exe) });
        (cmd, PathBuf::from("/data"))
    } else {
        let mut cmd = Command::new(if local { dir.join(exe) } else { PathBuf::from(exe) });
        cmd.current_dir(&dir);
        (cmd, data)
    };
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .args(&m.command[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    // A plugin gone wild must not take the hub along. Only calls that are allowed between fork and exec.
    // shortcut: the size is that of one file, count the whole folder if a plugin ever fills the disk with many.
    unsafe {
        cmd.pre_exec(|| {
            for (what, most) in [(libc::RLIMIT_FSIZE, 256 << 20), (libc::RLIMIT_NPROC, 768), (libc::RLIMIT_CORE, 0)] {
                libc::setrlimit(what, &libc::rlimit { rlim_cur: most, rlim_max: most });
            }
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            // When memory runs out, the kernel takes the plugin first.
            let file = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if file >= 0 {
                libc::write(file, c"1000".as_ptr().cast(), 4);
                libc::close(file);
            }
            Ok(())
        });
    }
    Ok((cmd, data))
}
