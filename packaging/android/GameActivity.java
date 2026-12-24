package org.springhill.clannadremake;

import android.app.ActivityManager;
import android.app.NativeActivity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.Insets;
import android.hardware.input.InputManager;
import android.view.InputDevice;
import android.util.SparseBooleanArray;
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
    private static native void gamepadRemoved();
    private static native boolean accessibilityEnabled();
    private static native void accessibilityNativeWindowChanged(boolean blocked);
    static native void accessibilitySubscreenTouch(long id,int phase,float x,float y,long target);
    private AccessibilityBridge accessibility;
    private boolean accessibilitySetup=true;
    private boolean gameResumed;
    private int activeControllerId = -1, nativeWindowCount;
    private android.os.Vibrator controllerVibrator;
    public synchronized boolean a11ySpeak(String text,long id){return accessibility!=null && accessibility.speak(text,id);}
    public synchronized int a11yStatus(long id){return accessibility==null?AccessibilityBridge.FAILED:accessibility.status(id);}
    public synchronized void a11yStop(){if(accessibility!=null)accessibility.stop();}
    public void a11yReaderHandoff(boolean enabled){if(accessibility!=null)accessibility.readerHandoff(enabled);}
    public void a11yPrepareExit(){if(accessibility!=null)accessibility.close();}
    public String a11yClipboard(){
        android.content.ClipData clip=getSystemService(android.content.ClipboardManager.class).getPrimaryClip();
        return clip==null||clip.getItemCount()==0?"":clip.getItemAt(0).coerceToText(this).toString();
    }
    public void a11ySetClipboard(String text){getSystemService(android.content.ClipboardManager.class).setPrimaryClip(android.content.ClipData.newPlainText("CLANNAD",text));}
    public void a11yVibrate(int ms){runOnUiThread(()->{
        if(!gameResumed || !hasWindowFocus() || nativeWindowCount != 0)return;
        android.os.Vibrator vibrator=(android.os.Vibrator)getSystemService(VIBRATOR_SERVICE);
        pulse(vibrator, ms);
    });}
    public void a11yControllerVibrate(int ms){runOnUiThread(()->{
        if(!gameResumed || !hasWindowFocus() || nativeWindowCount != 0)return;
        InputDevice pad=InputDevice.getDevice(activeControllerId);
        if(pad==null)return;
        controllerVibrator=Build.VERSION.SDK_INT>=31 ? pad.getVibratorManager().getDefaultVibrator() : pad.getVibrator();
        pulse(controllerVibrator, ms);
    });}
    private static void pulse(android.os.Vibrator vibrator,int ms){
        if(vibrator==null||!vibrator.hasVibrator()||ms<=0)return;
        try{
            if(Build.VERSION.SDK_INT>=26)vibrator.vibrate(android.os.VibrationEffect.createOneShot(Math.min(ms,1000),android.os.VibrationEffect.DEFAULT_AMPLITUDE));
            else vibrator.vibrate(Math.min(ms,1000));
        }catch(RuntimeException unsupported){/* Disconnected or unsupported hardware. */}
    }
    private void stopHaptics(){
        android.os.Vibrator phone=(android.os.Vibrator)getSystemService(VIBRATOR_SERVICE);
        cancelVibration(phone);
        cancelVibration(controllerVibrator);
        controllerVibrator=null;
    }
    private static void cancelVibration(android.os.Vibrator vibrator){
        try{if(vibrator!=null)vibrator.cancel();}catch(RuntimeException unsupported){/* Device may have disconnected. */}
    }
    private void rememberController(InputDevice input){
        if(input!=null && (input.supportsSource(InputDevice.SOURCE_GAMEPAD)
                || input.supportsSource(InputDevice.SOURCE_JOYSTICK)))activeControllerId=input.getId();
    }
    @Override public boolean dispatchKeyEvent(android.view.KeyEvent event){
        rememberController(event.getDevice());
        return super.dispatchKeyEvent(event);
    }
    @Override public boolean dispatchGenericMotionEvent(android.view.MotionEvent event){
        rememberController(event.getDevice());
        return super.dispatchGenericMotionEvent(event);
    }
    public void a11yNativeWindow(boolean open){
        runOnUiThread(()->{
            nativeWindowCount=Math.max(0,nativeWindowCount+(open?1:-1));
            accessibilityNativeWindowChanged(nativeWindowCount != 0);
            if(open)stopHaptics();
        });
        if(accessibility!=null){if(open)accessibility.beginNativeWindow();else accessibility.endNativeWindow();}
    }
    @Override public void startActivityForResult(Intent intent,int request){
        a11yNativeWindow(true);
        try{super.startActivityForResult(intent,request);}catch(RuntimeException error){a11yNativeWindow(false);throw error;}
    }

    private final SparseBooleanArray controllers = new SparseBooleanArray();
    private final InputManager.InputDeviceListener controllerListener = new InputManager.InputDeviceListener() {
        public void onInputDeviceAdded(int id) {
            InputDevice pad = InputDevice.getDevice(id);
            if (pad != null && pad.supportsSource(InputDevice.SOURCE_GAMEPAD)) controllers.put(id, true);
        }
        public void onInputDeviceChanged(int id) { onInputDeviceAdded(id); }
        public void onInputDeviceRemoved(int id) {
            if(activeControllerId==id){stopHaptics();activeControllerId=-1;}
            if (controllers.get(id)) {
                controllers.delete(id);
                gamepadRemoved();
            }
        }
    };
    private static native void requestExit();
    private static native void requestBack();
    private static native void setArtworkBudget(int mib);
    private static native void setInsets(int left, int top, int right, int bottom);
    static native boolean mountHdPack(long generation, byte[] manifest, boolean activate);
    static native void hdPackResult(String message);
    static native long openHdZip(int descriptor) throws java.io.IOException;
    static native long hdZipEntrySize(long archive, String name) throws java.io.IOException;
    static native byte[] readHdZip(long archive, String name, int limit) throws java.io.IOException;
    static native void closeHdZip(long archive);
    static native void selectOriginalDirectory(String tree, boolean accelerate);
    static native byte[] openingPortrait();
    /** 下屏点击回传。语义指令由 Rust 侧解析并复用手柄/触屏的 Action 通路。 */
    static native void subscreenCommand(String command);
    static native void subscreenState(int state);
    private final Subscreen subscreen = new Subscreen(this);
    /** Rust 每帧推来的面板快照。 */
    public void updateSubscreen(String panel) { subscreen.update(panel); }
    void subscreenTap(String command) { subscreenCommand(command); }
    /** 上屏要求下屏滚一格历史浮层。参数是「几格」，正数往下。 */
    void nudgeSubscreen(String steps) { subscreen.nudge(steps); }
    void notifySubscreenState(int state) { subscreenState(state); }
    private final OriginalAudio originalAudio = new OriginalAudio(this);
    public String openingAudioTool() { return getApplicationInfo().nativeLibraryDir + "/libclannad_op_audio.so"; }
    public String listOriginalResources(String uri, boolean artwork) throws Exception { return originalAudio.list(uri, artwork); }
    public String originalArtDirectory(String candidate) { return originalAudio.artDirectory(candidate); }
    public void chooseOriginalArtDirectory() { originalAudio.chooseArt(); }
    public void rememberOriginalArtDirectory(String uri) { originalAudio.rememberArt(uri); }
    static native void originalArtPicked(String uri, String error);
    private static native void submitGameText(long ticket, boolean accepted, String text);
    private android.app.AlertDialog textDialog;

    public void editGameText(long ticket, String title, String prompt, String initial,
                             String confirm, int limit, boolean numeric) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || textDialog != null) {
                submitGameText(ticket, false, "");
                return;
            }
            android.widget.EditText input = new android.widget.EditText(this);
            input.setSingleLine(true);
            input.setContentDescription(prompt);
            input.setHint(prompt);
            if (numeric) input.setInputType(android.text.InputType.TYPE_CLASS_NUMBER);
            input.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                    | android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI);
            input.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(limit)});
            input.setText(initial);
            input.selectAll();
            final boolean[] submitted = {false};

            android.app.AlertDialog dialog = new android.app.AlertDialog.Builder(this)
                    .setTitle(title)
                    .setMessage(prompt)
                    .setView(input)
                    .setNegativeButton("取消", null)
                    .setPositiveButton(confirm, (d, which) -> {
                        submitted[0] = true;
                    })
                    .create();
            input.setOnEditorActionListener((v, action, key) -> {
                if (action != android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                        && (key == null || key.getKeyCode() != android.view.KeyEvent.KEYCODE_ENTER)) {
                    return false;
                }
                if (key == null || key.getAction() == android.view.KeyEvent.ACTION_UP) {
                    dialog.getButton(android.app.AlertDialog.BUTTON_POSITIVE).performClick();
                }
                return true;
            });
            dialog.setOnDismissListener(d -> {
                if (textDialog != dialog) return;
                textDialog = null;
                a11yNativeWindow(false);
                // Return ownership only after the native window is gone.
                // The Rust transaction must not resume game focus mid-dismiss.
                submitGameText(ticket, submitted[0], submitted[0] ? input.getText().toString() : "");
            });
            textDialog = dialog;
            a11yNativeWindow(true);
            try {
                dialog.show();
                dialog.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
                input.requestFocus();
            } catch (RuntimeException unavailable) {
                if (textDialog == dialog) {
                    textDialog = null;
                    a11yNativeWindow(false);
                    submitGameText(ticket, false, "");
                }
            }
        });
    }

    private static final int ART_PATCH_REQUEST = 2175;
    private static final Intent PATCH_CANCEL = new Intent();
    private static final Intent PATCH_ERROR = new Intent();
    // Only the UI thread owns this callback. Rust waits and copies on its worker.
    private java.util.concurrent.ArrayBlockingQueue<Intent> patchResult;

    private void completePatchPicker(Intent data) {
        if (patchResult != null) {
            patchResult.offer(data);
            patchResult = null;
        }
    }

    private Intent awaitArtDocument(Intent pick) throws InterruptedException {
        java.util.concurrent.ArrayBlockingQueue<Intent> result =
                new java.util.concurrent.ArrayBlockingQueue<>(1);
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || patchResult != null) {
                result.offer(PATCH_ERROR);
                return;
            }
            patchResult = result;
            try {
                startActivityForResult(pick, ART_PATCH_REQUEST);
            } catch (RuntimeException e) {
                completePatchPicker(PATCH_ERROR);
            }
        });
        return result.take();
    }

    // Called on the Rust worker. Only expose the completed PNG or ZIP to SAF.
    public int exportArtFile(String source) {
        try {
            java.io.File file = new java.io.File(source);
            Intent save = new Intent(Intent.ACTION_CREATE_DOCUMENT);
            save.addCategory(Intent.CATEGORY_OPENABLE);
            save.setType(file.getName().endsWith(".zip") ? "application/zip" : "image/png");
            save.putExtra(Intent.EXTRA_TITLE, file.getName());
            save.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            Intent data = awaitArtDocument(save);
            if (data == PATCH_CANCEL) return 0;
            android.net.Uri uri = data.getData();
            if (uri == null || !"content".equals(uri.getScheme())) return -1;
            try (java.io.InputStream in = new java.io.FileInputStream(file);
                 java.io.OutputStream out = getContentResolver().openOutputStream(uri, "wt")) {
                if (out == null) return -1;
                byte[] buf = new byte[65536];
                int n;
                while ((n = in.read(buf)) != -1) out.write(buf, 0, n);
            }
            return 1;
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            return 0;
        } catch (java.io.IOException | RuntimeException error) {
            return -1;
        }
    }

    public int pickArtPatch(String folder, int mode) {
        try {
            Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            pick.addCategory(Intent.CATEGORY_OPENABLE);
            // Mode 4 accepts multiple patch ZIPs. Mode 0 is the settings editor.
            boolean patchBatch = mode == 4;
            boolean allowZip = mode == 0 || patchBatch;
            pick.setType(allowZip ? "*/*" : "image/*");
            if (!allowZip) pick.putExtra(Intent.EXTRA_MIME_TYPES,
                    new String[]{"image/png", "image/webp"});
            pick.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, mode != 1);
            pick.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            Intent data = awaitArtDocument(pick);
            if (data == PATCH_CANCEL) return 0;
            if (data == PATCH_ERROR) return -1;
            android.content.ClipData list = data.getClipData();
            int count = list == null ? 1 : list.getItemCount();
            if (count < 1 || count > 1024) return -2;
            byte[] buf = new byte[65536];
            long total = 0;
            boolean archives = false;
            for (int i = 0; i < count; i++) {
                android.net.Uri uri = list == null ? data.getData() : list.getItemAt(i).getUri();
                if (uri == null || !"content".equals(uri.getScheme())) return -1;
                String name;
                String column = android.provider.OpenableColumns.DISPLAY_NAME;
                try (android.database.Cursor cursor = getContentResolver().query(
                        uri, new String[]{column}, null, null, null)) {
                    if (cursor == null || !cursor.moveToFirst()) return -1;
                    name = cursor.getString(cursor.getColumnIndexOrThrow(column));
                }
                if (name == null || name.contains("/") || name.contains("\\")
                        || name.indexOf(0) >= 0 || name.length() > 255) return -2;
                String lower = name.toLowerCase(java.util.Locale.ROOT);
                boolean zip = lower.endsWith(".zip");
                if (i == 0) archives = zip;
                if (zip != archives) return -2;
                if (zip ? !allowZip || (!patchBatch && count != 1)
                        : !(lower.endsWith(".png") || lower.endsWith(".webp"))) return -2;
                java.io.File file = new java.io.File(folder, name);
                if (!file.createNewFile()) return -2;
                long length = 0;
                try (java.io.InputStream in = getContentResolver().openInputStream(uri);
                     java.io.OutputStream out = new java.io.FileOutputStream(file)) {
                    if (in == null) return -1;
                    int n;
                    while ((n = in.read(buf)) != -1) {
                        length += n;
                        total += n;
                        if (length > (zip ? 512L : 64L) << 20
                                || total > (zip ? 16L << 30 : 512L << 20)) return -3;
                        out.write(buf, 0, n);
                    }
                }
            }
            return count;
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            return 0;
        } catch (java.io.IOException | RuntimeException error) {
            return -1;
        }
    }

    private static final int SAVE_REQUEST = 2174;
    private static native void saveDirectoryPicked(String uri, String error);
    public String listOriginalSaves(String uri) throws Exception { return originalAudio.listSaves(uri); }
    public String exportSaves(String destination, String local) throws Exception {
        return SaveExport.publish(getContentResolver(), android.net.Uri.parse(destination), new java.io.File(local));
    }
    public void chooseOriginalSaves(boolean writable) {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                if (writable) intent.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
                startActivityForResult(intent, SAVE_REQUEST);
            } catch (RuntimeException error) {
                saveDirectoryPicked("", "无法打开系统文件选择器");
            }
        });
    }
    public int openOriginalResource(String uri) throws java.io.IOException { return originalAudio.open(uri); }
    public void originalAudioStatus(String state, String detail) {
        runOnUiThread(() -> {
            boolean setup=!"done".equals(state);
            if(accessibility!=null && accessibilitySetup!=setup){
                accessibilitySetup=setup;
                a11yNativeWindow(setup);
            }
            originalAudio.status(state, detail);
            if (!"checking".equals(state)) subscreen.gameReady(!setup);
        });
    }
    private final HdArtwork hdArtwork = new HdArtwork(this);

    // Called from the version-check worker. Keep intent handling on the UI thread.
    public boolean openRelease(String url) {
        if (!url.equals("https://github.com/MuRongxin/CLANNAD-remake/releases")
                && !url.startsWith("https://github.com/MuRongxin/CLANNAD-remake/releases/tag/")) return false;
        java.util.concurrent.FutureTask<Boolean> open = new java.util.concurrent.FutureTask<>(() -> {
            if (isFinishing() || isDestroyed()) return false;
            startActivity(new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)));
            return true;
        });
        runOnUiThread(open);
        try {
            return open.get(5, java.util.concurrent.TimeUnit.SECONDS);
        } catch (Exception unavailable) {
            open.cancel(false);
            return false;
        }
    }

    public void chooseHdPacks(boolean supplement) { hdArtwork.choose(supplement); }
    public void restoreHdPacks() { hdArtwork.restore(); }
    public long hdAssetZip(long generation, String path) throws java.io.IOException {
        return hdArtwork.assetZip(generation, path);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        a11yNativeWindow(false);
        if (request == ART_PATCH_REQUEST) {
            completePatchPicker(result == RESULT_OK && data != null ? data : PATCH_CANCEL);
            return;
        }
        if (request == SAVE_REQUEST) {
            android.net.Uri uri = result == RESULT_OK && data != null ? data.getData() : null;
            saveDirectoryPicked(uri == null ? "" : uri.toString(), "");
        }
        if (request == OriginalAudio.ART_REQUEST) originalAudio.artResult(result, data);
        if (request == OriginalAudio.REQUEST) originalAudio.result(result,data);
        if (request == HdArtwork.REQUEST) hdArtwork.result(result, data);
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if(accessibilityEnabled()){accessibility=new AccessibilityBridge(this);a11yNativeWindow(true);}
        InputManager inputs = getSystemService(InputManager.class);
        inputs.registerInputDeviceListener(controllerListener, null);
        for (int id : inputs.getInputDeviceIds()) controllerListener.onInputDeviceAdded(id);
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
        subscreen.start();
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
        if(!hasFocus)stopHaptics();
        if(accessibility!=null)accessibility.focused(hasFocus);
        if (hasFocus) enterFullscreen();
    }

    @Override
    public void onBackPressed() {
        requestBack();
    }

    // Called from android_main after the game loop has stopped. Never wait
    // here: NativeActivity needs that same thread to acknowledge onPause.
    public void finishGame() {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) return;
            if (isTaskRoot()) finishAndRemoveTask();
            else finish();
        });
    }

    @Override
    public void onConfigurationChanged(android.content.res.Configuration config) {
        super.onConfigurationChanged(config);
        View view = getWindow().getDecorView();
        view.requestLayout();
        view.requestApplyInsets();
        view.post(originalAudio::resize);
        enterFullscreen();
    }

    // Sample outside the render thread and recheck after temporary memory pressure.
    private final Runnable refreshBudget = new Runnable() {
        @Override public void run() {
            try {
                ActivityManager manager = getSystemService(ActivityManager.class);
                ActivityManager.MemoryInfo info = new ActivityManager.MemoryInfo();
                manager.getMemoryInfo(info);
                setArtworkBudget(HdArtwork.budgetMiB(info.totalMem, info.availMem, info.threshold,
                    manager.isLowRamDevice(), info.lowMemory));
            } catch (RuntimeException unavailable) {
                setArtworkBudget(0);
            }
            getWindow().getDecorView().postDelayed(this, 30000);
        }
    };

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (level >= TRIM_MEMORY_RUNNING_LOW) setArtworkBudget(0);
    }

    @Override
    public void onLowMemory() {
        setArtworkBudget(0);
        super.onLowMemory();
    }

    @Override
    protected void onPause() {
        gameResumed=false;
        stopHaptics();
        if(accessibility!=null){accessibility.resumed(false);accessibility.stop();}
        getWindow().getDecorView().removeCallbacks(refreshBudget);
        // A decoder may still be working after the last frame, before onStop.
        setArtworkBudget(0);
        subscreen.suspend();
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        gameResumed=true;
        if(accessibility!=null)accessibility.resumed(true);
        refreshBudget.run();
        subscreen.resume();
    }

    @Override
    public void finish() {
        // Release game-owned touch exploration before native teardown starts.
        if (accessibility != null) accessibility.resumed(false);
        super.finish();
    }

    @Override
    protected void onDestroy() {
        if(accessibility!=null)accessibility.close();
        // Wake winit before NativeActivity waits for the Rust thread to return.
        requestExit();
        if (textDialog != null) textDialog.dismiss();
        subscreen.stop();
        getSystemService(InputManager.class).unregisterInputDeviceListener(controllerListener);
        originalAudio.close();
        completePatchPicker(PATCH_CANCEL);
        hdArtwork.close();
        super.onDestroy();
        // winit allows one event loop per process. The next launch gets a fresh
        // game process, including after the user removes the task from Recents.
        Process.killProcess(Process.myPid());
    }
}
