package org.springhill.clannadremake;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.os.Bundle;
import java.util.ArrayList;
import java.util.List;
import java.io.File;
import java.io.RandomAccessFile;
import java.lang.reflect.Field;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;

/** Headless instrumentation: records requests instead of changing any reader. */
public final class AccessibilityContractTests extends Instrumentation {
    @Override public void onCreate(Bundle arguments) { super.onCreate(arguments); start(); }
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
    private static final class Recorder extends ContextWrapper {
        final List<Intent> broadcasts = new ArrayList<>();
        Recorder(Context base) { super(base); }
        @Override public void sendBroadcast(Intent intent) { broadcasts.add(new Intent(intent)); }
        @Override public android.content.ComponentName startService(Intent intent) {
            throw new SecurityException("Headless test never starts reader services");
        }
    }
    private void checkImmediateReaderRestore() throws Exception {
        Field requested = AccessibilityBridge.class.getDeclaredField("requestedReaders");
        requested.setAccessible(true);
        for (int operation = 0; operation < 5; ++operation) {
            final int currentOperation = operation;
            Recorder recorder = new Recorder(getTargetContext());
            AccessibilityBridge bridge = new AccessibilityBridge(recorder, false);
            runOnMainSync(() -> {
                try {
                    @SuppressWarnings("unchecked")
                    java.util.Set<String> readers = (java.util.Set<String>) requested.get(bridge);
                    readers.add("org.example.recordedreader");
                    switch (currentOperation) {
                        case 0: bridge.resumed(false); break;
                        case 1: bridge.focused(false); break;
                        case 2: bridge.beginNativeWindow(); break;
                        case 3: bridge.readerHandoff(false); break;
                        default: bridge.close(); break;
                    }
                    // No waitForIdleSync: restore must be sent within this
                    // callback, before NativeActivity can block or kill it.
                    check(recorder.broadcasts.size() == 4, "reader restore is synchronous on UI thread");
                    Intent[] expected = AccessibilityBridge.readerBroadcasts("org.example.recordedreader", true);
                    for (int i = 0; i < expected.length; ++i)
                        check(expected[i].getAction().equals(recorder.broadcasts.get(i).getAction()), "restore action before teardown");
                    check(readers.isEmpty(), "restored ownership retired once");
                } catch (ReflectiveOperationException error) { throw new AssertionError(error); }
            });
            bridge.close();
            waitForIdleSync();
            check(recorder.broadcasts.size() == 4, "duplicate exit callbacks do not repeat restoration");
        }
    }
    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            checkImmediateReaderRestore();
            for (boolean restore : new boolean[] {false, true}) {
                Intent[] intents = AccessibilityBridge.readerBroadcasts("org.example.reader", restore);
                check(intents.length == 4, "broadcast count");
                for (Intent intent : intents) check("org.example.reader".equals(intent.getPackage()), "package scope");
                check(intents[0].getAction().equals(restore ? "net.tatans.talkback.action_touch_exploration_start"
                        : "net.tatans.talkback.action_touch_exploration_stop"), "Tatan action");
                check("com.happydqy".equals(intents[0].getStringExtra("android.intent.extra.PACKAGE_NAME")), "Tatan token");
                check(intents[1].getAction().equals(restore ? "com.nirenr.talkman.ACTION_ENABLED_FEEDBACK"
                        : "com.nirenr.talkman.ACTION_DISENABLED_FEEDBACK"), "Talkman exact spelling");
                check(intents[2].getAction().equals(restore ? "android.intent.action.voiceback_open_barrier"
                        : "android.intent.action.voiceback_close_barrier"), "Voiceback action");
                check("com.android.talkback.SuperFree.USER_ACTION".equals(intents[3].getAction()), "SuperFree action");
                check(intents[3].getBooleanExtra("super_free_enabled", !restore) == restore, "SuperFree state");
                Intent service = AccessibilityBridge.readerService("org.example.reader", restore);
                check("com.dianming.phoneapp.SpeakServiceForApp".equals(service.getAction()), "Dianming action");
                check(service.getIntExtra("TouchExplorationMode", 0) == (restore ? 129 : 128), "Dianming state");
            }
            Recorder recorder = new Recorder(getTargetContext());
            AccessibilityBridge bridge = new AccessibilityBridge(recorder, false);
            bridge.resumed(true); bridge.focused(true);
            waitForIdleSync();
            int pause = recorder.broadcasts.size();
            check(pause % 4 == 0, "complete pause requests");
            bridge.beginNativeWindow(); waitForIdleSync();
            check(recorder.broadcasts.size() == pause * 2, "native UI restores every requested reader");
            bridge.focused(false); bridge.resumed(false); waitForIdleSync();
            check(recorder.broadcasts.size() == pause * 2, "no repeated restore");
            bridge.endNativeWindow(); bridge.resumed(true); bridge.focused(true); waitForIdleSync();
            check(recorder.broadcasts.size() == pause * 3, "return to game requests ownership again");
            bridge.readerHandoff(false);waitForIdleSync();
            check(recorder.broadcasts.size()==pause*4,"compatibility switch restores readers");
            bridge.readerHandoff(true);waitForIdleSync();
            check(recorder.broadcasts.size()==pause*5,"compatibility switch re-requests ownership");
            bridge.close(); waitForIdleSync();
            check(recorder.broadcasts.size() == pause * 6, "close restores readers");
            // Use the real device engine, writing to a private WAV. This checks
            // synthesis and completion callbacks without playing a sound.
            AccessibilityBridge real = new AccessibilityBridge(getTargetContext());
            try {
                Field ready = AccessibilityBridge.class.getDeclaredField("ready"); ready.setAccessible(true);
                Field synthesizer = AccessibilityBridge.class.getDeclaredField("tts"); synthesizer.setAccessible(true);
                long deadline = android.os.SystemClock.uptimeMillis() + 16000;
                boolean initialized = false;
                while (android.os.SystemClock.uptimeMillis() < deadline) {
                    synchronized (real) { initialized = ready.getBoolean(real); }
                    if (initialized) break;
                    android.os.SystemClock.sleep(100);
                }
                Field failed = AccessibilityBridge.class.getDeclaredField("failed"); failed.setAccessible(true);
                check(initialized, "real system TTS initialization, failed=" + failed.getBoolean(real));
                TextToSpeech engine;
                synchronized (real) { engine = (TextToSpeech) synthesizer.get(real); }
                final CountDownLatch done = new CountDownLatch(1);
                final boolean[] synthesisOk = {false};
                File wave = new File(getTargetContext().getCacheDir(), "a11y-synthesis-test.wav");
                runOnMainSync(() -> {
                    engine.setOnUtteranceProgressListener(new UtteranceProgressListener() {
                        @Override public void onStart(String id) { }
                        @Override public void onDone(String id) { synthesisOk[0] = true; done.countDown(); }
                        @Override public void onError(String id) { done.countDown(); }
                    });
                    check(engine.synthesizeToFile("无障碍语音测试。春日坂道。", null, wave, "headless-file") == TextToSpeech.SUCCESS,
                            "system TTS file request");
                });
                check(done.await(30, TimeUnit.SECONDS) && synthesisOk[0], "real TTS completion callback");
                check(wave.length() > 44, "nonempty synthesized audio");
                try (RandomAccessFile audio = new RandomAccessFile(wave, "r")) {
                    check(audio.readInt() == 0x52494646, "RIFF header");
                    audio.seek(8); check(audio.readInt() == 0x57415645, "WAVE header");
                }
                check(wave.delete(), "remove private synthesis fixture");
            } finally { real.close(); waitForIdleSync(); }
            result.putString("stream", "PASS vendor contracts and lifecycle; recorded broadcasts=" + recorder.broadcasts.size()
                    + "; real system TTS synthesized WAV and completion received; no audio playback, no reader state changed, no Activity launched\n");
            finish(Activity.RESULT_OK, result);
        } catch (Throwable error) {
            result.putString("stream", "FAIL " + error.toString() + "\n");
            finish(Activity.RESULT_CANCELED, result);
        }
    }
}
