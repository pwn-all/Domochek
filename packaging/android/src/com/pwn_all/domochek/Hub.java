package com.pwn_all.domochek;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.wifi.WifiManager;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import java.io.BufferedReader;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.Inet4Address;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.SecureRandom;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.NoSuchElementException;
import java.util.Scanner;

/** Keeps the hub and the camera server running, as systemd does on Linux. */
public final class Hub extends Service {
    static final int PORT = 8080;
    /** Where the hub is in the home network, for the people in front of the screen. */
    static volatile String address;
    /** The run of the hub that has answered last, and how often it was started since. */
    private static volatile Process answered;
    private static volatile int starts;

    static boolean running() {
        Process p = answered;
        return p != null && p.isAlive();
    }

    static boolean failing() {
        return starts > 3;
    }

    static boolean wanted(Context c) {
        return c.getSharedPreferences("hub", MODE_PRIVATE).getBoolean("on", false);
    }

    static void start(Context c) {
        c.getSharedPreferences("hub", MODE_PRIVATE).edit().putBoolean("on", true).apply();
        c.startForegroundService(new Intent(c, Hub.class));
    }

    static void stop(Context c) {
        c.getSharedPreferences("hub", MODE_PRIVATE).edit().putBoolean("on", false).apply();
        c.stopService(new Intent(c, Hub.class));
    }

    private volatile boolean stopped;
    private volatile Process hub, cameras;
    private PowerManager.WakeLock awake;
    private WifiManager.WifiLock wifi;
    private WifiManager.MulticastLock multicast;
    private Radio radio;

    private final ConnectivityManager.NetworkCallback network = new ConnectivityManager.NetworkCallback() {
        /** Wi-Fi and a cable may both be there: the first one counts as long as it lasts. */
        private final Map<Network, String> addresses = new LinkedHashMap<>();
        private String named;

        @Override
        public void onLinkPropertiesChanged(Network n, LinkProperties p) {
            String first = null;
            for (LinkAddress a : p.getLinkAddresses()) {
                if (first == null && a.getAddress() instanceof Inet4Address) first = a.getAddress().getHostAddress();
            }
            if (first == null) addresses.remove(n);
            else addresses.put(n, first);
            look();
        }

        @Override
        public void onLost(Network n) {
            addresses.remove(n);
            look();
        }

        private void look() {
            String now = addresses.isEmpty() ? null : addresses.values().iterator().next();
            address = now;
            if (now == null || now.equals(named)) return;
            // The certificate names the address, and the hub writes it when it starts.
            named = now;
            if (hub != null) hub.destroy();
        }
    };

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        String running = getString(R.string.running);
        getSystemService(NotificationManager.class).createNotificationChannel(new NotificationChannel("hub", running, NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, Main.class), PendingIntent.FLAG_IMMUTABLE);
        startForeground(1, new Notification.Builder(this, "hub").setSmallIcon(R.drawable.house).setContentTitle("Domochek")
                .setContentText(getString(R.string.tap)).setContentIntent(open).setOngoing(true).build());
        return START_STICKY;
    }

    @Override
    @SuppressWarnings("deprecation") // The lock that took its place works only while the app is on the screen.
    public void onCreate() {
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "domochek:hub");
        awake.acquire();
        WifiManager w = getSystemService(WifiManager.class);
        // Some boxes know only the cable.
        if (w != null) {
            wifi = w.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "domochek:hub");
            wifi.acquire();
            // Without it the hub hears neither the search for domochek.local nor the devices that announce themselves.
            multicast = w.createMulticastLock("domochek:hub");
            multicast.acquire();
        }
        radio = new Radio(this);
        getSystemService(ConnectivityManager.class).registerNetworkCallback(new NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI).addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET).build(), network);

        byte[] random = new byte[16];
        new SecureRandom().nextBytes(random);
        StringBuilder password = new StringBuilder();
        for (byte b : random) password.append(String.format("%02x", b));
        File config = new File(getFilesDir(), "go2rtc.yaml");
        try (InputStream in = getAssets().open("go2rtc.yaml")) {
            String text = new Scanner(in, "UTF-8").useDelimiter("\\A").next().replace("@PASSWORD@", password);
            Files.write(config.toPath(), text.getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            Log.e("Domochek", "the settings of the camera server cannot be written", e);
        }
        String data = new File(getFilesDir(), "hub").getPath();
        Map<String, String> settings = new HashMap<>();
        settings.put("DOMOCHEK_DATA", data);
        settings.put("DOMOCHEK_HTTP_PORT", "" + PORT);
        settings.put("DOMOCHEK_HTTPS_PORT", "8443");
        settings.put("DOMOCHEK_GO2RTC_PASSWORD", password.toString());
        new Thread(() -> keep(true, settings, "domochek")).start();
        new Thread(() -> keep(false, new HashMap<>(), "go2rtc", "-config", config.getPath())).start();
    }

    /** Starts the program, and again whenever it ends: the hub does so by itself after a backup was restored. */
    private void keep(boolean isHub, Map<String, String> environment, String... command) {
        String name = command[0];
        command[0] = getApplicationInfo().nativeLibraryDir + "/lib" + name + ".so";
        // Right after the device has started the Wi-Fi takes a moment.
        for (int i = 0; isHub && address == null && !stopped && i < 40; i++) SystemClock.sleep(250);
        while (!stopped) {
            if (isHub) starts++;
            try {
                ProcessBuilder b = new ProcessBuilder(command).directory(getFilesDir()).redirectErrorStream(true);
                b.environment().putAll(environment);
                b.environment().put("TMPDIR", getCacheDir().getPath());
                b.environment().put("NO_COLOR", "1");
                Process p = b.start();
                if (isHub) {
                    hub = p;
                    radio.tell(p.getOutputStream());
                    new Thread(() -> listen(p)).start();
                } else {
                    cameras = p;
                }
                // It may have been stopped between the question above and this line.
                if (stopped) p.destroy();
                try (BufferedReader said = new BufferedReader(new InputStreamReader(p.getInputStream(), StandardCharsets.UTF_8))) {
                    for (String line; (line = said.readLine()) != null; ) Log.i("Domochek", name + ": " + line);
                } catch (IOException e) {
                    // destroy() ends the reading at once; the program itself still puts its data away.
                }
                Log.i("Domochek", name + " has ended: " + p.waitFor());
            } catch (IOException | InterruptedException e) {
                Log.e("Domochek", name + " cannot run", e);
            }
            SystemClock.sleep(2000);
        }
    }

    /** Waits until this run of the hub answers. That it was started says little: another app may have taken one of its ports. */
    private static void listen(Process p) {
        for (; p.isAlive(); SystemClock.sleep(500)) {
            try (Socket s = new Socket("127.0.0.1", PORT)) {
                s.setSoTimeout(5000);
                s.getOutputStream().write("GET /api/status HTTP/1.0\r\nHost: localhost\r\n\r\n".getBytes(StandardCharsets.UTF_8));
                // What another app on this port would not say.
                if (!new Scanner(s.getInputStream(), "UTF-8").useDelimiter("\\A").next().contains("needsSetup")) continue;
                answered = p;
                starts = 0;
                return;
            } catch (IOException | NoSuchElementException e) {
                // Not yet.
            }
        }
    }

    @Override
    public void onDestroy() {
        stopped = true;
        starts = 0;
        // A polite end: the hub still writes down its last measurements.
        if (hub != null) hub.destroy();
        if (cameras != null) cameras.destroy();
        getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
        radio.close();
        if (multicast != null) multicast.release();
        if (wifi != null) wifi.release();
        awake.release();
        address = null;
    }
}
