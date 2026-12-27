package com.pwn_all.domochek;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.provider.Settings;
import android.view.View;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.cert.CertificateFactory;
import java.util.StringJoiner;

/** The switch, and the address to open on every other device. Everything else happens in the browser. */
public final class Main extends Activity {
    private final Handler clock = new Handler(Looper.getMainLooper());
    private boolean refused;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        setContentView(R.layout.main);
        findViewById(R.id.toggle).setOnClickListener(v -> {
            if (Hub.wanted(this)) {
                Hub.stop(this);
            } else {
                if (Build.VERSION.SDK_INT >= 33) requestPermissions(new String[] {"android.permission.POST_NOTIFICATIONS"}, 0);
                Hub.start(this);
            }
            show();
        });
        findViewById(R.id.open).setOnClickListener(v -> go(new Intent(Intent.ACTION_VIEW, Uri.parse("http://localhost:" + Hub.PORT))));
        findViewById(R.id.battery).setOnClickListener(v ->
                go(new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + getPackageName()))));
        findViewById(R.id.radio).setOnClickListener(v -> {
            if (Radio.allowed(this)) {
                go(new Intent(Settings.ACTION_BLUETOOTH_SETTINGS));
            } else {
                refused = shouldShowRequestPermissionRationale(Radio.PERMISSION);
                requestPermissions(new String[] {Radio.PERMISSION}, 1);
            }
        });
    }

    /** After two refusals Android does not ask any more and says no by itself; then only its settings help. */
    @Override
    public void onRequestPermissionsResult(int code, String[] asked, int[] answers) {
        if (code == 1 && !Radio.allowed(this) && !refused && !shouldShowRequestPermissionRationale(Radio.PERMISSION))
            go(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + getPackageName())));
    }

    /** A TV box may have no browser, and some makers take the page about the battery away. */
    private void go(Intent intent) {
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            Toast.makeText(this, R.string.nothing_opens, Toast.LENGTH_LONG).show();
        }
    }

    /** To compare on each device before one trusts the hub's certificate there; the installer on Linux shows the same. */
    private String fingerprint() {
        try (InputStream in = Files.newInputStream(new File(getFilesDir(), "hub/ca.crt").toPath())) {
            byte[] sum = MessageDigest.getInstance("SHA-256").digest(CertificateFactory.getInstance("X.509").generateCertificate(in).getEncoded());
            StringJoiner hex = new StringJoiner(":");
            for (byte b : sum) hex.add(String.format("%02X", b));
            return getString(R.string.fingerprint) + "\n" + hex;
        } catch (IOException | GeneralSecurityException e) {
            return ""; // The hub writes the certificate when it starts for the first time.
        }
    }

    /** Only what is new: a screen reader would read out the same words every second. */
    private void say(int id, String text) {
        TextView view = findViewById(id);
        if (!text.contentEquals(view.getText())) view.setText(text);
    }

    private void show() {
        boolean on = Hub.wanted(this);
        boolean ready = on && Hub.running(), failing = on && !ready && Hub.failing();
        String address = ready ? Hub.address : null;
        boolean free = getSystemService(PowerManager.class).isIgnoringBatteryOptimizations(getPackageName());
        say(R.id.status, getString(!on ? R.string.off : failing ? R.string.failing : !ready ? R.string.starting : address == null ? R.string.no_network : R.string.running));
        say(R.id.address, address == null ? "" : "http://" + address + ":" + Hub.PORT);
        say(R.id.hint, !on ? getString(R.string.hint_off) : failing ? getString(R.string.hint_failing) : address == null ? "" : getString(R.string.hint_on));
        say(R.id.toggle, getString(on ? R.string.stop : R.string.start));
        say(R.id.fingerprint, on ? fingerprint() : "");
        findViewById(R.id.address).setVisibility(address != null ? View.VISIBLE : View.GONE);
        findViewById(R.id.open).setVisibility(ready ? View.VISIBLE : View.GONE);
        findViewById(R.id.battery).setVisibility(on && !free ? View.VISIBLE : View.GONE);
        boolean allowed = Radio.allowed(this);
        say(R.id.radio, getString(allowed ? R.string.bluetooth_off : R.string.bluetooth));
        findViewById(R.id.radio).setVisibility(on && Radio.possible(this) && !(allowed && Radio.on(this)) ? View.VISIBLE : View.GONE);
        clock.removeCallbacksAndMessages(null);
        clock.postDelayed(this::show, 1000);
    }

    @Override
    protected void onResume() {
        super.onResume();
        // Android stops the service of an app that was forced to end; opening the app brings it back.
        if (Hub.wanted(this)) Hub.start(this);
        show();
    }

    @Override
    protected void onPause() {
        super.onPause();
        clock.removeCallbacksAndMessages(null);
    }
}
