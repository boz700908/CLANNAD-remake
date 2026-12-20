package org.springhill.clannadremake;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ResolveInfo;
import android.os.Handler;
import android.os.Looper;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.view.accessibility.AccessibilityManager;
import java.util.HashSet;
import java.util.Set;

/** Game-owned speech and temporary reader handoff. A request is not an acknowledgement. */
final class AccessibilityBridge implements AutoCloseable {
    static final int PENDING = 0, SPEAKING = 1, FINISHED = 2, FAILED = 3;
    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Set<String> requestedReaders = new HashSet<>();
    private TextToSpeech tts;
    private boolean ready, failed, closed, resumed, focused, readerHandoff = true;
    private int nativeWindows;
    private long current = Long.MIN_VALUE, generation;
    private int state = FINISHED;
    private String pending;

    AccessibilityBridge(Context context) {
        this(context, true);
    }

    AccessibilityBridge(Context context, boolean initializeSpeech) {
        this.context = context;
        if (!initializeSpeech) return;
        main.post(() -> {
            synchronized (this) {
                if (closed) return;
                tts = new TextToSpeech(context.getApplicationContext(), this::initialized);
            }
        });
        main.postDelayed(() -> {
            synchronized (this) {
                if (!ready && !closed) { failed = true; pending = null; state = FAILED; }
            }
        }, 15000);
    }

    private void initialized(int status) {
        main.post(() -> {
            synchronized (this) {
                if (closed || failed || tts == null) return;
                if (status != TextToSpeech.SUCCESS) { failed = true; pending = null; state = FAILED; return; }
                ready = true;
                tts.setOnUtteranceProgressListener(new UtteranceProgressListener() {
                    private void update(String id, int value) {
                        synchronized (AccessibilityBridge.this) {
                            if (!closed && id.equals(current + "/" + generation)) state = value;
                        }
                    }
                    @Override public void onStart(String id) { update(id, SPEAKING); }
                    @Override public void onDone(String id) { update(id, FINISHED); }
                    @Override public void onError(String id) { update(id, FAILED); }
                    @Override public void onError(String id, int error) { update(id, FAILED); }
                    @Override public void onStop(String id, boolean interrupted) { update(id, FINISHED); }
                });
                main.post(() -> { synchronized (this) { submit(); } });
            }
        });
    }

    synchronized boolean speak(String text, long id) {
        if (closed || failed || text == null || text.trim().isEmpty()) return false;
        current = id;
        pending = text;
        state = PENDING;
        final long ticket = ++generation;
        main.post(() -> { synchronized (this) { if (!closed && generation == ticket) submit(); } });
        return true;
    }

    private void submit() {
        if (!ready || pending == null || closed) return;
        String text = pending;
        pending = null;
        // The shared Rust scheduler decides when to stop; Java adds one utterance.
        if (tts.speak(text, TextToSpeech.QUEUE_ADD, null, current + "/" + generation) == TextToSpeech.ERROR) state = FAILED;
    }

    synchronized int status(long id) { return closed || failed ? FAILED : id == current ? state : FINISHED; }

    synchronized void stop() {
        pending = null;
        current = Long.MIN_VALUE;
        state = FINISHED;
        ++generation;
        // FIFO on the main handler guarantees that a subsequent speak cannot
        // overtake this stop, including requests made from the native thread.
        main.post(() -> { synchronized (this) { if (tts != null) tts.stop(); } });
    }

    private void onMain(Runnable action) {
        // Lifecycle callbacks already run here. Posting their restore behind
        // NativeActivity teardown can leave readers paused until a timeout.
        if (Looper.myLooper() == main.getLooper()) action.run();
        else main.post(action);
    }

    void resumed(boolean value) { onMain(() -> { resumed = value; handoff(); }); }
    void focused(boolean value) { onMain(() -> { focused = value; handoff(); }); }
    void beginNativeWindow() { onMain(() -> { ++nativeWindows; handoff(); }); }
    void endNativeWindow() { onMain(() -> { nativeWindows = Math.max(0, nativeWindows - 1); handoff(); }); }
    void readerHandoff(boolean enabled) { onMain(() -> { readerHandoff = enabled; handoff(); }); }

    private void handoff() {
        boolean own = !closed && readerHandoff && resumed && focused && nativeWindows == 0;
        if (!own) {
            for (String reader : requestedReaders) requestReader(context, reader, true);
            requestedReaders.clear();
            return;
        }
        AccessibilityManager manager = (AccessibilityManager) context.getSystemService(Context.ACCESSIBILITY_SERVICE);
        if (manager == null) return;
        for (AccessibilityServiceInfo service : manager.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_SPOKEN)) {
            ResolveInfo resolve = service.getResolveInfo();
            if (resolve == null || resolve.serviceInfo == null) continue;
            String reader = resolve.serviceInfo.packageName;
            if (requestedReaders.add(reader)) requestReader(context, reader, false);
        }
    }

    /** Exact vendor contracts supplied by the user. No global accessibility setting is changed. */
    static void requestReader(Context context, String reader, boolean restore) {
        for (Intent intent : readerBroadcasts(reader, restore)) send(context, intent);
        Intent service = readerService(reader, restore);
        try {
            ResolveInfo info = context.getPackageManager().resolveService(service, 0);
            if (info != null && info.serviceInfo != null && reader.equals(info.serviceInfo.packageName)) {
                service.setComponent(new ComponentName(reader, info.serviceInfo.name));
                context.startService(service);
            }
        } catch (RuntimeException ignored) { /* Version or background restrictions: request unconfirmed. */ }
    }

    static Intent[] readerBroadcasts(String reader, boolean restore) {
        return new Intent[] {
            new Intent(restore ? "net.tatans.talkback.action_touch_exploration_start"
                : "net.tatans.talkback.action_touch_exploration_stop")
                .putExtra("android.intent.extra.PACKAGE_NAME", "com.happydqy").setPackage(reader),
            new Intent(restore ? "com.nirenr.talkman.ACTION_ENABLED_FEEDBACK"
                : "com.nirenr.talkman.ACTION_DISENABLED_FEEDBACK").setPackage(reader),
            new Intent(restore ? "android.intent.action.voiceback_open_barrier"
                : "android.intent.action.voiceback_close_barrier").setPackage(reader),
            new Intent("com.android.talkback.SuperFree.USER_ACTION")
                .putExtra("super_free_enabled", restore).setPackage(reader)
        };
    }

    static Intent readerService(String reader, boolean restore) {
        return new Intent("com.dianming.phoneapp.SpeakServiceForApp").setPackage(reader)
                .putExtra("TouchExplorationMode", restore ? 129 : 128);
    }

    private static void send(Context context, Intent intent) {
        try { context.sendBroadcast(intent); } catch (RuntimeException ignored) { /* Unsupported reader/version. */ }
    }

    @Override public void close() {
        synchronized (this) {
            if (closed) return;
            closed = true;
            pending = null;
            ++generation;
        }
        onMain(() -> {
            handoff();
            // Reader ownership is restored before speech-engine shutdown.
            main.post(() -> {
                synchronized (this) { if (tts != null) { tts.stop(); tts.shutdown(); tts = null; } }
            });
        });
    }
}
