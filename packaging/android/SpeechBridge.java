package org.springhill.clannadremake;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.icu.text.BreakIterator;
import android.media.AudioAttributes;
import android.os.Build;
import android.os.Bundle;
import android.speech.tts.TextToSpeech;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * Speech output on the platform alone.
 *
 * <p>Two paths, chosen the way prism's Android backends choose between them:
 * the screen reader while one is running and asking for spoken feedback, and
 * the platform text-to-speech engine otherwise. The screen reader path posts a
 * {@code TYPE_ANNOUNCEMENT} accessibility event; the engine path speaks through
 * {@link TextToSpeech}. Neither needs a native helper library.
 *
 * <p>The Rust speech worker drives this class through JNI. Every method takes
 * failure as an answer instead of throwing, because the game must keep running
 * when speech does not.
 */
final class SpeechBridge {
    /** The engine refuses inputs of 4000 characters; segments stay below that. */
    private static final int MAX_SEGMENT = 3800;
    /** How long the engine gets to report itself ready. */
    private static final long PREPARE_TIMEOUT_SECONDS = 10;
    /** Speech rate is a multiple of the engine's pace, and 0.5 is neutral. */
    private static final double SLOWEST = 0.35;
    private static final double FASTEST = 3.0;

    private static final Object LOCK = new Object();
    private static Context context;
    private static TextToSpeech engine;
    private static boolean engineReady;
    private static float rate = 1.0f;
    private static float volume = 1.0f;
    /** Some screen readers drop a repeated line unless the text differs. */
    private static String repeated = "";

    private SpeechBridge() {}

    /** Keeps the application context: the activity may go before speech does. */
    static void install(Context value) {
        if (value == null) {
            return;
        }
        final Context application = value.getApplicationContext();
        synchronized (LOCK) {
            context = application == null ? value : application;
        }
    }

    private static Context installed() {
        synchronized (LOCK) {
            return context;
        }
    }

    private static AccessibilityManager manager(Context ctx) {
        return (AccessibilityManager) ctx.getSystemService(Context.ACCESSIBILITY_SERVICE);
    }

    /** The running services that ask for spoken feedback, or null when none. */
    private static List<AccessibilityServiceInfo> spoken() {
        final Context ctx = installed();
        if (ctx == null) {
            return null;
        }
        final AccessibilityManager manager = manager(ctx);
        if (manager == null || !manager.isEnabled()) {
            return null;
        }
        final List<AccessibilityServiceInfo> services =
                manager.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_SPOKEN);
        return services == null || services.isEmpty() ? null : services;
    }

    /** Whether a screen reader is running and listening to announcements. */
    static boolean isScreenReader() {
        return spoken() != null;
    }

    /** The screen reader's own name, or null when none is running. */
    static String screenReaderName() {
        final Context ctx = installed();
        if (ctx == null) {
            return null;
        }
        final List<AccessibilityServiceInfo> services = spoken();
        if (services == null) {
            return null;
        }
        final AccessibilityManager manager = manager(ctx);
        if (manager != null && manager.isTouchExplorationEnabled()) {
            final String description = describe(ctx, services.get(0));
            if (description != null) {
                return description;
            }
        }
        for (AccessibilityServiceInfo info : services) {
            final String id = info.getId();
            if (id != null && id.contains("com.nirenr.talkman")) {
                final String description = describe(ctx, info);
                if (description != null) {
                    return description;
                }
            }
        }
        return null;
    }

    private static String describe(Context ctx, AccessibilityServiceInfo info) {
        if (info == null) {
            return null;
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                final CharSequence text = info.loadDescription(ctx.getPackageManager());
                if (text != null && text.length() > 0) {
                    return text.toString();
                }
            }
            if (info.getResolveInfo() == null || info.getResolveInfo().serviceInfo == null) {
                return null;
            }
            final CharSequence label = info.getResolveInfo().serviceInfo.loadLabel(ctx.getPackageManager());
            return label == null || label.length() == 0 ? null : label.toString();
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    /** Starts the platform engine. True once it can speak. */
    static boolean prepare() {
        final Context ctx = installed();
        if (ctx == null) {
            return false;
        }
        synchronized (LOCK) {
            if (engineReady) {
                return true;
            }
        }
        final CountDownLatch started = new CountDownLatch(1);
        final int[] status = {Integer.MIN_VALUE};
        final TextToSpeech created;
        try {
            // The listener may run before this constructor returns, so it must
            // not touch any field.
            created =
                    new TextToSpeech(
                            ctx,
                            value -> {
                                status[0] = value;
                                started.countDown();
                            });
        } catch (RuntimeException e) {
            return false;
        }
        try {
            if (!started.await(PREPARE_TIMEOUT_SECONDS, TimeUnit.SECONDS)) {
                shutdown(created);
                return false;
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            shutdown(created);
            return false;
        }
        if (status[0] != TextToSpeech.SUCCESS) {
            shutdown(created);
            return false;
        }
        try {
            try {
                created.setLanguage(Locale.getDefault());
            } catch (RuntimeException ignored) {
                // A missing language pack still leaves the engine usable.
            }
            created.setSpeechRate(rate);
            created.setAudioAttributes(
                    new AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_ASSISTANCE_ACCESSIBILITY)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                            .build());
        } catch (RuntimeException e) {
            shutdown(created);
            return false;
        }
        synchronized (LOCK) {
            engine = created;
            engineReady = true;
        }
        return true;
    }

    /** Reads the line through the platform engine. */
    static boolean speak(String text, boolean interrupt) {
        final TextToSpeech speaking;
        synchronized (LOCK) {
            speaking = engineReady ? engine : null;
        }
        if (speaking == null || text == null || text.isEmpty()) {
            return false;
        }
        final Bundle parameters = new Bundle();
        parameters.putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, volume);
        final List<String> segments = segments(text);
        for (int index = 0; index < segments.size(); index++) {
            final int queue =
                    index == 0 && interrupt ? TextToSpeech.QUEUE_FLUSH : TextToSpeech.QUEUE_ADD;
            try {
                if (speaking.speak(segments.get(index), queue, parameters, null)
                        != TextToSpeech.SUCCESS) {
                    return false;
                }
            } catch (RuntimeException e) {
                return false;
            }
        }
        return true;
    }

    static boolean isSpeaking() {
        final TextToSpeech speaking;
        synchronized (LOCK) {
            speaking = engineReady ? engine : null;
        }
        if (speaking == null) {
            return false;
        }
        try {
            return speaking.isSpeaking();
        } catch (RuntimeException e) {
            return false;
        }
    }

    static void stop() {
        final TextToSpeech speaking;
        synchronized (LOCK) {
            speaking = engineReady ? engine : null;
        }
        if (speaking == null) {
            return;
        }
        try {
            speaking.stop();
        } catch (RuntimeException ignored) {
            // Nothing to do: the next utterance flushes anyway.
        }
    }

    /** Stops whatever the screen reader is reading. */
    /**
     * Puts text on the clipboard, for the copy and append gestures.
     *
     * <p>The caller decides what goes there; this only hands it to the
     * platform. A refusal is reported instead of thrown, like everything else
     * here, so a copy that cannot happen never interrupts the game.
     */
    static boolean copy(String text) {
        if (text == null || text.isEmpty()) {
            return false;
        }
        final Context value;
        synchronized (LOCK) {
            value = context;
        }
        if (value == null) {
            return false;
        }
        try {
            ClipboardManager manager =
                    (ClipboardManager) value.getSystemService(Context.CLIPBOARD_SERVICE);
            if (manager == null) {
                return false;
            }
            manager.setPrimaryClip(ClipData.newPlainText("CLANNAD", text));
            return true;
        } catch (RuntimeException ignored) {
            return false;
        }
    }

    static void interrupt() {
        final Context ctx = installed();
        if (ctx == null) {
            return;
        }
        final AccessibilityManager manager = manager(ctx);
        if (manager == null) {
            return;
        }
        try {
            manager.interrupt();
        } catch (RuntimeException ignored) {
            // The next announcement replaces it anyway.
        }
    }

    /** Rate on the game's scale, 0..1, where 0.5 is the engine's own pace. */
    static void setRate(float value) {
        final float multiplier = multiplier(value);
        synchronized (LOCK) {
            rate = multiplier;
            if (engineReady && engine != null) {
                try {
                    engine.setSpeechRate(multiplier);
                } catch (RuntimeException ignored) {
                    // The engine keeps its previous pace.
                }
            }
        }
    }

    /** Volume on the game's scale, 0..1, where 0.5 already means full. */
    static void setVolume(float value) {
        final float gain = Math.min(1.0f, Math.max(0.0f, value) * 2.0f);
        synchronized (LOCK) {
            volume = gain;
        }
    }

    private static float multiplier(float value) {
        final double t = Math.min(1.0, Math.max(0.0, value));
        final double logSlowest = Math.log(SLOWEST);
        final double logFastest = Math.log(FASTEST);
        final double log =
                t <= 0.5
                        ? logSlowest + (0.0 - logSlowest) * (t / 0.5)
                        : (logFastest - 0.0) * ((t - 0.5) / 0.5);
        return (float) Math.exp(log);
    }

    /** Reads the line through the running screen reader. */
    static boolean announce(String text, boolean interrupt) {
        final Context ctx = installed();
        if (ctx == null || text == null || text.isEmpty()) {
            return false;
        }
        final AccessibilityManager manager = manager(ctx);
        if (manager == null || !manager.isEnabled()) {
            return false;
        }
        if (interrupt) {
            try {
                manager.interrupt();
            } catch (RuntimeException ignored) {
                // The event below still replaces what is being read.
            }
        }
        final AccessibilityEvent event = announcement();
        event.setEventType(AccessibilityEvent.TYPE_ANNOUNCEMENT);
        event.setPackageName(ctx.getPackageName());
        synchronized (LOCK) {
            event.getText().add(text + repeated);
            repeated = repeated.length() > 100 ? "" : repeated + " ";
        }
        try {
            manager.sendAccessibilityEvent(event);
        } catch (RuntimeException e) {
            recycle(event);
            return false;
        }
        recycle(event);
        return true;
    }

    @SuppressWarnings("deprecation")
    private static AccessibilityEvent announcement() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // From 30 the constructor is public and events are not pooled.
            return new AccessibilityEvent();
        }
        return AccessibilityEvent.obtain(AccessibilityEvent.TYPE_ANNOUNCEMENT);
    }

    private static void recycle(AccessibilityEvent event) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            event.recycle();
        }
    }

    private static List<String> segments(String text) {
        final ArrayList<String> out = new ArrayList<>();
        if (text.length() <= MAX_SEGMENT) {
            out.add(text);
            return out;
        }
        final BreakIterator sentences = BreakIterator.getSentenceInstance(Locale.getDefault());
        int start = 0;
        while (start < text.length()) {
            final int hard = Math.min(start + MAX_SEGMENT, text.length());
            int cut = boundary(sentences, text, start, hard);
            if (cut <= start) {
                cut = grapheme(text, start, hard);
            }
            while (cut > start && Character.isWhitespace(text.charAt(cut - 1))) {
                cut--;
            }
            if (cut <= start) {
                cut = hard;
            }
            out.add(text.substring(start, cut));
            start = cut;
            while (start < text.length() && Character.isWhitespace(text.charAt(start))) {
                start++;
            }
        }
        return out;
    }

    /** The last sentence end at or before {@code hard}, or -1 when there is none. */
    private static int boundary(BreakIterator iterator, String text, int start, int hard) {
        iterator.setText(text);
        int before = -1;
        for (int at = iterator.following(start);
                at != BreakIterator.DONE && at <= hard;
                at = iterator.next()) {
            before = at;
        }
        return before;
    }

    /** A cut that never splits a surrogate pair. */
    private static int grapheme(String text, int start, int hard) {
        if (hard >= text.length()) {
            return text.length();
        }
        int cut = hard;
        if (cut > start && Character.isHighSurrogate(text.charAt(cut - 1))) {
            cut--;
        }
        return cut > start ? cut : hard;
    }

    private static void shutdown(TextToSpeech value) {
        if (value == null) {
            return;
        }
        try {
            value.stop();
        } catch (RuntimeException ignored) {
            // Shutting down regardless.
        }
        try {
            value.shutdown();
        } catch (RuntimeException ignored) {
            // Shutting down regardless.
        }
    }
}
