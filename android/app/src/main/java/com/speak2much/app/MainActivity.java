package com.speak2much.app;

import android.Manifest;
import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.KeyEvent;

/**
 * The window of the app. Everything you see is drawn by the Rust app
 * (libspeak2much_android.so); this class only does what needs Java.
 * The Rust side calls these methods (see client/src/android.rs).
 */
public class MainActivity extends NativeActivity {
    private static final int ASK = 1;
    private volatile String link;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        keepLink(getIntent());
        askMicPermission();
        // Android 13+: the back button and the back gesture come here. (The native
        // window takes every key itself, so dispatchKeyEvent never sees them.)
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::backPressed);
        }
        // how much of the screen the keyboard covers (the app keeps that space free)
        final android.view.View decor = getWindow().getDecorView();
        decor.getViewTreeObserver().addOnGlobalLayoutListener(() -> {
            int kb = 0;
            if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowInsets wi = decor.getRootWindowInsets();
                if (wi != null) {
                    kb = wi.getInsets(android.view.WindowInsets.Type.ime()).bottom
                            - wi.getInsets(android.view.WindowInsets.Type.navigationBars()).bottom;
                }
            } else {
                android.graphics.Rect r = new android.graphics.Rect();
                decor.getWindowVisibleDisplayFrame(r);
                int h = decor.getRootView().getHeight();
                kb = h - r.bottom;
                if (kb < h / 6) kb = 0; // just the navigation bar
            }
            keyboard = Math.max(0, kb);
            int top = 0, bottom = 0;
            android.view.WindowInsets wi = decor.getRootWindowInsets();
            if (wi != null) {
                if (Build.VERSION.SDK_INT >= 30) {
                    android.graphics.Insets b = wi.getInsets(android.view.WindowInsets.Type.systemBars()
                            | android.view.WindowInsets.Type.displayCutout());
                    top = b.top;
                    bottom = b.bottom;
                } else {
                    top = wi.getSystemWindowInsetTop();
                    bottom = wi.getSystemWindowInsetBottom();
                }
            }
            bars = (Math.min(Math.max(top, 0), 0x7fff) << 16) | Math.min(Math.max(bottom, 0), 0xffff);
        });
    }

    private volatile int keyboard;
    private volatile int bars;

    /** Status bar height in the high 16 bits, navigation bar in the low 16 (pixels). */
    public int systemBars() {
        return bars;
    }

    /** Height of the on-screen keyboard in pixels (0 when hidden). */
    public int keyboardHeight() {
        return keyboard;
    }

    /**
     * The Rust side can't start over inside the same process (its window library
     * never lets go of the old activity), so if Android destroys this one we end the
     * process cleanly instead of freezing. The app handles every config change
     * itself (see the manifest), so this only happens when the app is really closing.
     */
    @Override
    protected void onDestroy() {
        stopService(new Intent(this, CallService.class));
        android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        keepLink(intent);
    }

    private void keepLink(Intent i) {
        if (i != null && i.getData() != null && "speak2much".equals(i.getData().getScheme())) {
            link = i.getData().toString();
        }
    }

    private volatile boolean back;

    /** The back button: noted for the app (which goes back a page) and passed on so it redraws. */
    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        if (e.getKeyCode() == KeyEvent.KEYCODE_BACK) {
            if (e.getAction() == KeyEvent.ACTION_UP) backPressed();
        }
        return super.dispatchKeyEvent(e);
    }

    private void backPressed() {
        back = true;
        try {
            wake();
        } catch (Throwable t) {
            // the app polls the flag anyway
        }
    }

    /** Draws a frame now (Rust side). */
    private native void wake();

    /** Was back pressed since the last call? */
    public boolean takeBack() {
        boolean b = back;
        back = false;
        return b;
    }

    /** The speak2much:// link we were opened with, once. */
    public String takeLink() {
        String l = link;
        link = null;
        return l;
    }

    public boolean hasMicPermission() {
        return checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }

    public void askMicPermission() {
        runOnUiThread(() -> {
            java.util.List<String> want = new java.util.ArrayList<>();
            if (!hasMicPermission()) want.add(Manifest.permission.RECORD_AUDIO);
            if (Build.VERSION.SDK_INT >= 33
                    && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                want.add(Manifest.permission.POST_NOTIFICATIONS);
            }
            if (!want.isEmpty()) requestPermissions(want.toArray(new String[0]), ASK);
        });
    }

    /** In a server: a notification keeps the microphone working with the screen off. */
    public void setInCall(boolean on) {
        runOnUiThread(() -> {
            Intent i = new Intent(this, CallService.class);
            if (on) {
                if (!hasMicPermission()) return;
                try {
                    if (Build.VERSION.SDK_INT >= 26) startForegroundService(i);
                    else startService(i);
                } catch (Exception e) {
                    // Android can refuse while the app is in the background; it's tried again next time
                }
            } else {
                stopService(i);
            }
        });
    }

    public void openUrl(String url) {
        runOnUiThread(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
            } catch (Exception e) {
                // no browser
            }
        });
    }
}
