package com.pwn_all.domochek;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/** After a restart of the device or an update of the app the hub goes on, if it was on. */
public final class Boot extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (Hub.wanted(context)) Hub.start(context);
    }
}
