package com.pwn_all.domochek;

import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothManager;
import android.bluetooth.le.BluetoothLeScanner;
import android.bluetooth.le.ScanCallback;
import android.bluetooth.le.ScanFilter;
import android.bluetooth.le.ScanResult;
import android.bluetooth.le.ScanSettings;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelUuid;
import android.os.SystemClock;
import android.util.Log;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

/** Listens to the Bluetooth sensors around and tells the hub what they say, see src/adapters/bluetooth/android.rs. */
final class Radio extends ScanCallback {
    static final String PERMISSION = "android.permission.BLUETOOTH_SCAN";

    // With the screen off Android hears only what it was asked to look for. A test of the hub compares these with what it understands.
    private static final int[] MAKERS = {0x0001, 0x0059, 0x02e1, 0x0499, 0x0702, 0x0757, 0x089a, 0x0969, 0x09c7, 0x2449, 0x3254, 0x8801, 0xec88, 0xef88};
    private static final int[] SERVICES = {0x000d, 0x181a, 0x2a6e, 0xfcd2, 0xfd3d};
    private static final String[] NAMES = {"sps", "tps"};

    private final Context context;
    private final HandlerThread thread = new HandlerThread("radio");
    private final Handler clock;
    private final AtomicInteger waiting = new AtomicInteger();
    private OutputStream hub;
    private String said;
    private BluetoothLeScanner scanner;
    private long since;

    /** Before Android 12 an app that looks for devices has to know where it is, all the time. A hub does not ask for that. */
    static boolean possible(Context c) {
        return Build.VERSION.SDK_INT >= 31 && c.getPackageManager().hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE);
    }

    static boolean allowed(Context c) {
        return c.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED;
    }

    static boolean on(Context c) {
        BluetoothAdapter a = c.getSystemService(BluetoothManager.class).getAdapter();
        return a != null && a.isEnabled();
    }

    Radio(Context context) {
        this.context = context;
        thread.start();
        clock = new Handler(thread.getLooper());
        clock.post(this::look);
    }

    /** The hub has started, maybe again. */
    void tell(OutputStream hub) {
        clock.post(() -> {
            this.hub = hub;
            said = null;
            say();
        });
    }

    void close() {
        clock.post(this::stop);
        thread.quitSafely();
    }

    /** Asks again and again, because people switch Bluetooth off, and give and take the permission. */
    private void look() {
        boolean can = possible(context) && allowed(context) && on(context);
        // Android slows down whoever listens for more than ten minutes at a time.
        if (!can || SystemClock.elapsedRealtime() - since > 300_000) stop();
        if (can && scanner == null) start();
        say();
        clock.postDelayed(this::look, 10_000);
    }

    private void start() {
        List<ScanFilter> filters = new ArrayList<>();
        for (int id : MAKERS) filters.add(new ScanFilter.Builder().setManufacturerData(id, new byte[0]).build());
        for (int id : SERVICES) {
            ParcelUuid uuid = ParcelUuid.fromString(String.format("0000%04x-0000-1000-8000-00805f9b34fb", id));
            filters.add(new ScanFilter.Builder().setServiceData(uuid, new byte[0]).build());
        }
        for (String name : NAMES) filters.add(new ScanFilter.Builder().setDeviceName(name).build());
        // Without pauses: a door says only for a moment that it was opened, and the device is on its charger.
        ScanSettings settings = new ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build();
        BluetoothLeScanner s = context.getSystemService(BluetoothManager.class).getAdapter().getBluetoothLeScanner();
        if (s == null) return;
        try {
            s.startScan(filters, settings, this);
            scanner = s;
            since = SystemClock.elapsedRealtime();
        } catch (IllegalStateException | SecurityException e) {
            Log.w("Domochek", "Bluetooth was switched off or forbidden just now", e);
        }
    }

    private void stop() {
        if (scanner == null) return;
        try {
            scanner.stopScan(this);
        } catch (IllegalStateException | SecurityException e) {
            // Then it does not listen any more either.
        }
        scanner = null;
    }

    private void say() {
        String now = scanner != null ? "on" : "off";
        if (now.equals(said)) return;
        said = now;
        write(now);
    }

    @Override
    public void onScanResult(int type, ScanResult result) {
        if (result.getScanRecord() == null) return;
        // While the hub is busy, a flood in the air must not fill the memory.
        if (waiting.get() > 500) return;
        waiting.incrementAndGet();
        StringBuilder line = new StringBuilder(result.getDevice().getAddress()).append(' ');
        for (byte b : result.getScanRecord().getBytes()) line.append(String.format("%02x", b));
        clock.post(() -> {
            waiting.decrementAndGet();
            write(line.toString());
        });
    }

    @Override
    public void onScanFailed(int error) {
        Log.w("Domochek", "Bluetooth cannot listen: " + error);
        clock.post(() -> {
            scanner = null;
            say();
        });
    }

    private void write(String line) {
        if (hub == null) return;
        try {
            hub.write((line + "\n").getBytes(StandardCharsets.US_ASCII));
            hub.flush();
        } catch (IOException e) {
            hub = null; // It has ended; the next one gets a line of its own.
        }
    }
}
