//! Modbus TCP, as much as inverters and wallboxes need: reading holding registers (function 3) or input registers (function 4)
//! and writing one (function 6, or 16 for those who know no other).
use super::*;
use std::collections::BTreeSet;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const CLOSED: &str = "There is no answer. Check the address and switch on Modbus TCP in the settings of the device.";
const NONSENSE: &str = "The answer makes no sense. Is this the right address?";

/// The device understood the question and answered with an exception code.
#[derive(Debug)]
pub struct Refused(u8);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self.0 {
            1..=3 => "The device does not have this value or does not accept it.",
            5 | 6 => "The device is busy. Try again in a moment.",
            10 | 11 => "Nothing answers under this unit number.",
            _ => "The device reports a fault.",
        })
    }
}
impl std::error::Error for Refused {}

/// Opened for one round of questions and closed again: some devices serve only one connection at a time.
pub struct Modbus {
    stream: TcpStream,
    turn: u16,
}

impl Modbus {
    pub async fn open(link: &Link) -> Result<Self> {
        let url: axum::http::Uri = link.url("modbus", "")?.parse().ok().context(CLOSED)?;
        let address = (url.host().unwrap_or_default().trim_matches(['[', ']']), url.port_u16().unwrap_or(502));
        let stream = timeout(Duration::from_secs(3), TcpStream::connect(address)).await.ok().and_then(Result::ok).context(CLOSED)?;
        Ok(Self { stream, turn: 0 })
    }

    pub async fn read(&mut self, unit: u8, at: u16, count: u16) -> Result<Vec<u16>> {
        self.registers(unit, 3, at, count).await
    }
    /// With function 3 or 4: many makers keep what is measured in input registers.
    pub async fn registers(&mut self, unit: u8, function: u8, at: u16, count: u16) -> Result<Vec<u16>> {
        let said = self.ask(unit, function, at, count, &[]).await?;
        ensure!(said.len() == 1 + 2 * count as usize && said[0] as usize == said.len() - 1, NONSENSE);
        Ok(said[1..].as_chunks().0.iter().map(|b| u16::from_be_bytes(*b)).collect())
    }
    /// These registers, as far as the device has them. Only what lies side by side is asked for at once: many devices refuse
    /// a block with a hole in it.
    pub async fn gather(&mut self, unit: u8, function: u8, places: impl IntoIterator<Item = u16>) -> Result<HashMap<u16, u16>> {
        let mut places = places.into_iter().collect::<BTreeSet<_>>().into_iter().peekable();
        let mut out = HashMap::new();
        while let Some(from) = places.next() {
            let mut count = 1;
            while count < 125 && places.next_if(|p| *p == from + count).is_some() {
                count += 1;
            }
            out.extend((from..).zip(lacking(self.registers(unit, function, from, count).await)?));
        }
        Ok(out)
    }
    pub async fn write(&mut self, unit: u8, at: u16, value: u16) -> Result<()> {
        let said = self.ask(unit, 6, at, value, &[]).await?;
        ensure!(said == [at.to_be_bytes(), value.to_be_bytes()].concat(), NONSENSE);
        Ok(())
    }
    /// One register with the function for several.
    pub async fn write16(&mut self, unit: u8, at: u16, value: u16) -> Result<()> {
        let [high, low] = value.to_be_bytes();
        let said = self.ask(unit, 16, at, 1, &[2, high, low]).await?;
        ensure!(said == [at.to_be_bytes(), [0, 1]].concat(), NONSENSE);
        Ok(())
    }

    /// What follows the function code in the answer. All functions take two numbers, one of them `more`.
    async fn ask(&mut self, unit: u8, function: u8, a: u16, b: u16, more: &[u8]) -> Result<Vec<u8>> {
        self.turn = self.turn.wrapping_add(1);
        let [turn, a, b] = [self.turn, a, b].map(u16::to_be_bytes);
        let exchange = async {
            let head = [turn[0], turn[1], 0, 0, 0, 6 + more.len() as u8, unit, function, a[0], a[1], b[0], b[1]];
            self.stream.write_all(&[&head, more].concat()).await.ok().context(SILENT)?;
            loop {
                let mut head = [0; 7];
                self.stream.read_exact(&mut head).await.ok().context(SILENT)?;
                let len = u16::from_be_bytes([head[4], head[5]]) as usize;
                ensure!(head[2..4] == [0, 0] && (3..=254).contains(&len), NONSENSE);
                let mut said = vec![0; len - 1];
                self.stream.read_exact(&mut said).await.ok().context(SILENT)?;
                // Anything else is the late answer to an earlier question.
                if head[..2] == turn {
                    return Ok(said);
                }
            }
        };
        let mut said = timeout(Duration::from_secs(3), exchange).await.ok().context(SILENT)??;
        match said.remove(0) {
            f if f == function => Ok(said),
            f if f == function | 0x80 => bail!(Refused(said[0])),
            _ => bail!(NONSENSE),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use tokio::time::Instant;

    /// Function, register and value of a request, and when it came.
    pub type Asked = Arc<Mutex<Vec<(u8, u16, u16, Instant)>>>;

    /// A device with these registers, holding and input alike, under one unit number; everything else is refused with an exception.
    pub async fn fake(unit: u8, registers: impl IntoIterator<Item = (u16, u16)>) -> (Link, Asked) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (host, asked) = (listener.local_addr().unwrap().to_string(), Asked::default());
        let (log, map) = (asked.clone(), Arc::new(Mutex::new(registers.into_iter().collect::<HashMap<_, _>>())));
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let (log, map) = (log.clone(), map.clone());
                tokio::spawn(async move {
                    let mut q = [0; 12];
                    while s.read_exact(&mut q).await.is_ok() {
                        let (f, at, mut n) = (q[7], u16::from_be_bytes([q[8], q[9]]), u16::from_be_bytes([q[10], q[11]]));
                        if f == 16 {
                            // One register: how many bytes, and its value.
                            let mut more = [0; 3];
                            s.read_exact(&mut more).await.unwrap();
                            n = u16::from_be_bytes([more[1], more[2]]);
                        }
                        log.lock().unwrap().push((f, at, n, Instant::now()));
                        let mut map = map.lock().unwrap().clone();
                        let read = || (0..n).map(|i| map.get(&(at.checked_add(i)?)).copied()).collect::<Option<Vec<u16>>>();
                        let said = match f {
                            _ if q[6] != unit => vec![f | 0x80, 11],
                            3 | 4 => read()
                                .map_or(vec![f | 0x80, 2], |v| [vec![f, 2 * n as u8], v.into_iter().flat_map(u16::to_be_bytes).collect()].concat()),
                            _ => {
                                map.insert(at, n);
                                q[7..].to_vec()
                            }
                        };
                        let answer = [&q[..4], &(said.len() as u16 + 1).to_be_bytes(), &[q[6]], &said].concat();
                        s.write_all(&answer).await.unwrap();
                    }
                });
            }
        });
        (Link { id: "link".into(), answers: Map::from_iter([("host".into(), json!(host))]), ..Default::default() }, asked)
    }

    #[tokio::test]
    async fn answers_and_exceptions() {
        let (link, asked) = fake(1, [(10, 7), (11, 0xffff)]).await;
        let mut m = Modbus::open(&link).await.unwrap();
        assert_eq!(m.read(1, 10, 2).await.unwrap(), [7, 0xffff]);
        assert_eq!(m.registers(1, 4, 10, 1).await.unwrap(), [7]);
        assert_eq!(asked.lock().unwrap().last().map(|(f, at, n, _)| (*f, *at, *n)), Some((4, 10, 1)));
        assert_eq!(m.read(1, 11, 2).await.unwrap_err().downcast::<Refused>().unwrap().0, 2);
        assert!(m.read(2, 10, 1).await.unwrap_err().to_string().contains("unit number"));
        asked.lock().unwrap().clear();
        assert_eq!(m.gather(1, 3, [11, 10, 14]).await.unwrap(), HashMap::from([(10, 7), (11, 0xffff)]));
        assert_eq!(asked.lock().unwrap().iter().map(|(_, at, n, _)| (*at, *n)).collect::<Vec<_>>(), [(10, 2), (14, 1)]);
        m.write(1, 5014, 1).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().map(|(f, at, v, _)| (*f, *at, *v)), Some((6, 5014, 1)));
        m.write16(1, 5006, 0x0302).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().map(|(f, at, v, _)| (*f, *at, *v)), Some((16, 5006, 0x0302)));
        assert_eq!(m.read(1, 10, 1).await.unwrap(), [7]);
        let nobody = Link { answers: Map::from_iter([("host".into(), json!("127.0.0.1:1"))]), ..Default::default() };
        assert_eq!(Modbus::open(&nobody).await.err().unwrap().to_string(), CLOSED);
    }

    #[tokio::test]
    async fn a_strange_answer_is_an_error_and_a_late_one_is_skipped() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = json!(listener.local_addr().unwrap().to_string());
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut q = [0; 12];
            s.read_exact(&mut q).await.unwrap();
            // Turn 9 was never asked; then the real answer.
            s.write_all(&[0, 9, 0, 0, 0, 5, 1, 3, 2, 0, 1, 0, 1, 0, 0, 0, 5, 1, 3, 2, 0, 42]).await.unwrap();
            s.read_exact(&mut q).await.unwrap();
            // One register was asked for, two are announced.
            s.write_all(&[0, 2, 0, 0, 0, 5, 1, 3, 4, 0, 1]).await.unwrap();
            s.read_exact(&mut q).await.unwrap();
            s.write_all(&[0, 3, 0, 0, 0xff, 0xff, 1]).await.unwrap();
        });
        let mut m = Modbus::open(&Link { answers: Map::from_iter([("host".into(), host)]), ..Default::default() }).await.unwrap();
        assert_eq!(m.read(1, 0, 1).await.unwrap(), [42]);
        assert_eq!(m.read(1, 0, 1).await.unwrap_err().to_string(), NONSENSE);
        assert_eq!(m.read(1, 0, 1).await.unwrap_err().to_string(), NONSENSE);
    }
}
