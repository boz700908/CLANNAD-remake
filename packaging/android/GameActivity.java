package org.springhill.clannadremake;

import android.app.NativeActivity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.view.DisplayCutout;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;

public final class GameActivity extends NativeActivity {
    static { System.loadLibrary("clannad_remake"); }
    // The speech layer lives in its own library. Loading it here, instead of
    // letting the Rust side dlopen it, is what makes the runtime give it a
    // JavaVM; it needs Android 8.0, and a device below that or a broken build
    // simply keeps quiet rather than failing to start.
    static {
        if (Build.VERSION.SDK_INT >= 26) {
            try { System.loadLibrary("prism"); } catch (UnsatisfiedLinkError ignored) { }
        }
    }
    private static native void requestExit();
    private static native void requestBack();
    private static native void setInsets(int left, int top, int right, int bottom);
    static native boolean mountHdPack(long generation, byte[] manifest, boolean activate);
    static native void hdPackResult(String message);
    static native long openHdZip(int descriptor) throws java.io.IOException;
    static native long hdZipEntrySize(long archive, String name) throws java.io.IOException;
    static native byte[] readHdZip(long archive, String name, int limit) throws java.io.IOException;
    static native void closeHdZip(long archive);
    static native void selectOriginalDirectory(String tree, boolean accelerate);
    static native byte[] openingPortrait();
    private final OriginalAudio originalAudio = new OriginalAudio(this);
    public String openingAudioTool() { return getApplicationInfo().nativeLibraryDir + "/libclannad_op_audio.so"; }
    public String listOriginalResources(String uri, boolean artwork) throws Exception { return originalAudio.list(uri, artwork); }
    public String originalArtDirectory(String candidate) { return originalAudio.artDirectory(candidate); }
    public void chooseOriginalArtDirectory() { originalAudio.chooseArt(); }
    public void rememberOriginalArtDirectory(String uri) { originalAudio.rememberArt(uri); }
    static native void originalArtPicked(String uri, String error);
    public int openOriginalResource(String uri) throws java.io.IOException { return originalAudio.open(uri); }
    public void originalAudioStatus(String state, String detail) { originalAudio.status(state,detail); }
    private final HdArtwork hdArtwork = new HdArtwork(this);

    public void chooseHdPacks(boolean supplement) { hdArtwork.choose(supplement); }
    public void restoreHdPacks() { hdArtwork.restore(); }
    public byte[] readHdAsset(long generation, String path, int length) throws java.io.IOException {
        return hdArtwork.read(generation, path, length);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == OriginalAudio.ART_REQUEST) originalAudio.artResult(result, data);
        if (request == OriginalAudio.REQUEST) originalAudio.result(result,data);
        if (request == HdArtwork.REQUEST) hdArtwork.result(result, data);
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // prism keeps the context it reaches the speech engine with in a Java
        // static that its own manifest provider normally fills in. This APK is
        // assembled by hand rather than by the Android Gradle plugin, so that
        // provider is never merged in, and the activity runs in its own
        // process besides. The game process therefore hands prism the context
        // itself, before the native side asks for a backend. It goes through
        // reflection because prism's classes are built for Java 21 and the
        // packaging step still compiles with Java 17.
        if (Build.VERSION.SDK_INT >= 26) {
            try {
                Class.forName("com.github.ethindp.prism.PrismContext")
                        .getMethod("set", android.content.Context.class)
                        .invoke(null, this);
            } catch (Throwable ignored) {
            }
        }
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams params = window.getAttributes();
            params.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            window.setAttributes(params);
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            window.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) window.setNavigationBarContrastEnforced(false);
        window.getDecorView().addOnLayoutChangeListener((view, left, top, right, bottom,
                oldLeft, oldTop, oldRight, oldBottom) -> {
            if (right - left != oldRight - oldLeft || bottom - top != oldBottom - oldTop) {
                view.post(originalAudio::resize);
            }
        });
        window.getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            int left, top, right, bottom;
            if (Build.VERSION.SDK_INT >= 30) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                left = bars.left; top = bars.top; right = bars.right; bottom = bars.bottom;
            } else {
                left = insets.getSystemWindowInsetLeft(); top = insets.getSystemWindowInsetTop();
                right = insets.getSystemWindowInsetRight(); bottom = insets.getSystemWindowInsetBottom();
                if (Build.VERSION.SDK_INT >= 28) {
                    DisplayCutout cutout = insets.getDisplayCutout();
                    if (cutout != null) {
                        left = Math.max(left, cutout.getSafeInsetLeft());
                        top = Math.max(top, cutout.getSafeInsetTop());
                        right = Math.max(right, cutout.getSafeInsetRight());
                        bottom = Math.max(bottom, cutout.getSafeInsetBottom());
                    }
                }
            }
            // System gestures remain available over fullscreen content. Only
            // visible bars and physical cutouts need layout space.
            setInsets(left, top, right, bottom);
            view.post(originalAudio::resize);
            return insets;
        });
        window.getDecorView().requestApplyInsets();
        window.getDecorView().post(this::enterFullscreen);
    }

    private void enterFullscreen() {
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                controller.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                controller.hide(WindowInsets.Type.systemBars());
            }
        } else {
            window.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) enterFullscreen();
    }

    @Override
    public void onBackPressed() {
        requestBack();
    }

    @Override
    protected void onDestroy() {
        // Wake winit before NativeActivity waits for the Rust thread to return.
        requestExit();
        originalAudio.close();
        hdArtwork.close();
        super.onDestroy();
        // winit allows one event loop per process. The next launch gets a fresh
        // game process, including after the user removes the task from Recents.
        Process.killProcess(Process.myPid());
    }
}
