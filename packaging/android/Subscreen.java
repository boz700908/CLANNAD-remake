package org.springhill.clannadremake;

import android.app.Presentation;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.hardware.display.DisplayManager;
import android.os.SystemClock;
import android.text.Layout;
import android.text.SpannableString;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.text.style.ForegroundColorSpan;
import android.util.Log;
import android.view.Display;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/** A presentation is optional. Only a successfully drawn panel can take over input. */
final class Subscreen implements DisplayManager.DisplayListener {
    private static final String TAG = "CLANNAD_SUBSCREEN";
    // Keep in sync with src/dualscreen.rs.
    static final int OFF = 0, WAITING = 1, READING = 2, CHOICES = 3;
    private final GameActivity activity;
    private DisplayManager manager;
    private Presentation presentation;
    private PanelView view;
    private android.app.AlertDialog prompt;
    private int offered = Display.INVALID_DISPLAY;
    private int allowed = Display.INVALID_DISPLAY;
    private int state = OFF;
    private boolean resumed;
    private boolean gameReady;
    private String latest;
    private boolean pending;

    Subscreen(GameActivity activity) {
        this.activity = activity;
    }

    void start() {
        manager = activity.getSystemService(DisplayManager.class);
        if (manager != null) manager.registerDisplayListener(this, null);
    }

    void gameReady(boolean ready) {
        gameReady = ready;
        if (ready) refresh();
        else dismiss();
    }

    void stop() {
        suspend();
        if (manager != null) manager.unregisterDisplayListener(this);
        manager = null;
    }

    void suspend() {
        resumed = false;
        dismiss();
    }

    void resume() {
        resumed = true;
        activity.getWindow().getDecorView().post(this::refresh);
    }

    private void publish(int next) {
        if (state == next) return;
        state = next;
        activity.notifySubscreenState(next);
    }

    // Rust publishes on a worker thread. Coalesce updates; never retain a
    // previous session's dialogue after a display has been disconnected.
    void update(String json) {
        synchronized (this) {
            latest = json;
            if (pending) return;
            pending = true;
        }
        activity.runOnUiThread(this::flush);
    }

    private void flush() {
        String payload;
        synchronized (this) {
            payload = latest;
            latest = null;
            pending = false;
        }
        if (view != null && payload != null) view.apply(payload);
    }

    void nudge(String steps) {
        activity.runOnUiThread(() -> {
            if (view != null) view.nudge(steps);
        });
    }

    static boolean eligible(int id, int main, boolean valid, int power, int flags) {
        return valid && id != main && id != Display.DEFAULT_DISPLAY
            && id != Display.INVALID_DISPLAY && power == Display.STATE_ON
            && (flags & Display.FLAG_PRIVATE) == 0;
    }

    private boolean eligible(Display display) {
        if (display == null) return false;
        int main = activity.getWindowManager().getDefaultDisplay().getDisplayId();
        return eligible(display.getDisplayId(), main, display.isValid(),
                        display.getState(), display.getFlags());
    }

    private void refresh() {
        if (manager == null || !resumed || !gameReady || activity.isFinishing()
                || activity.isDestroyed()) return;
        if (presentation != null) {
            if (presentation.isShowing() && eligible(presentation.getDisplay())) return;
            dismiss();
        }
        if (prompt != null) {
            if (eligible(manager.getDisplay(offered))) return;
            dismiss();
        }
        if (allowed != Display.INVALID_DISPLAY) {
            Display target = manager.getDisplay(allowed);
            if (eligible(target)) attach(target);
            return;
        }
        // A TV or a casting session is also a presentation display. Do not
        // create a window or send dialogue to it without an explicit choice.
        for (Display display : manager.getDisplays(DisplayManager.DISPLAY_CATEGORY_PRESENTATION)) {
            if (eligible(display)) { offer(display); return; }
        }
        // Some handhelds only register their lower panel as a normal display.
        for (Display display : manager.getDisplays()) {
            if (eligible(display)) { offer(display); return; }
        }
    }

    private void offer(Display display) {
        int id = display.getDisplayId();
        if (offered == id) return;
        offered = id;
        android.app.AlertDialog dialog = new android.app.AlertDialog.Builder(activity)
            .setTitle("在副屏阅读对白？")
            .setMessage("对白、选项和历史记录将移到「" + display.getName()
                + "」。请确认这块屏幕支持触控。断开后会自动恢复单屏。")
            .setNegativeButton("保持单屏", null)
            .setPositiveButton("启用副屏", (d, which) -> {
                if (prompt != d || !resumed || !gameReady || !eligible(display)) return;
                allowed = id;
                prompt = null;
                attach(display);
            }).create();
        prompt = dialog;
        dialog.setOnDismissListener(d -> {
            if (prompt == d) prompt = null;
        });
        try {
            dialog.show();
        } catch (RuntimeException e) {
            prompt = null;
            Log.w(TAG, "Cannot offer external display", e);
        }
    }

    private void attach(Display target) {
        try {
            Presentation next = new Presentation(activity, target);
            next.getWindow().addFlags(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE);
            next.getWindow().setBackgroundDrawable(new ColorDrawable(PanelView.PAPER));
            PanelView panel = new PanelView(activity, this);
            next.setContentView(panel);
            next.setOnDismissListener(d -> {
                if (presentation == d) dismiss();
            });
            presentation = next;
            view = panel;
            next.show();
            publish(WAITING);
        } catch (RuntimeException e) {
            allowed = Display.INVALID_DISPLAY;
            dismiss();
            Log.w(TAG, "Cannot show secondary window", e);
        }
    }

    private void dismiss() {
        publish(OFF);
        view = null;
        synchronized (this) { latest = null; }
        if (prompt != null) {
            offered = Display.INVALID_DISPLAY;
            prompt.dismiss();
            prompt = null;
        }
        Presentation old = presentation;
        presentation = null;
        if (old != null && old.isShowing()) {
            try { old.dismiss(); } catch (RuntimeException ignored) { }
        }
    }

    @Override public void onDisplayAdded(int id) { refresh(); }

    @Override public void onDisplayRemoved(int id) {
        if (id == offered || id == allowed) {
            offered = allowed = Display.INVALID_DISPLAY;
            dismiss();
        }
        refresh();
    }

    @Override public void onDisplayChanged(int id) { refresh(); }

    static int frameState(boolean visible, boolean valid, boolean choice, int count, int drawn) {
        if (!visible || !valid) return WAITING;
        if (!choice) return READING;
        return count > 0 && drawn == count ? CHOICES : WAITING;
    }

    /**
     * 副屏上的绘制与点击。
     *
     * <p>版式：顶栏 12%（章节 / 日期）、阅读区 72%、底栏 16%。阅读区里放一张抬起的
     * 「纸」——正文顶部对齐、上一句与推进箭头压在纸底。纸的边框用本体那张卡片的
     * 颜色（{@code #C9D5DD}），空白才像版面而不是没画完。
     *
     * <p>所有尺寸都从 {@code min(宽, 高) / 480} 推出来：1280×960 时 1u = 2px，
     * 换一台副屏分辨率不用改一个数字。
     */
    private static final class PanelView extends View {
        /** 窗口底色。真正的纸面由 {@link #recolor()} 现算，这里只是第一帧的兜底。 */
        static final int PAPER = 0xFFE5EBF1;
        /**
         * 主题色。默认值等同「固定雾蓝」，{@link #recolor()} 按主题 + 场景色相覆盖。
         *
         * <p>这些不能在绘制里写死：纸色要跟着上屏那幅画的色相走，而色相每场都不同。
         */
        private int cPaper = 0xFFE5EBF1;
        private int cPaper2 = 0xFFC9D5E2;
        private int cSheet = 0xFFEEF2F6;
        /** 纸页下缘、被纸自己挡住的暗部。不是另一个颜色，是同一张纸的背部。 */
        private int cSheet2 = 0xFFE7EDF3;
        private int cSheetEdge = 0xFFC9D5DD;
        private int cInk = 0xFF293F53;
        /** 打字机还没露出来的字。要比正文浅，又不能浅到看不出还有下文。 */
        private int cUnread = 0xFFA3B3C4;
        private int cMuted = 0xFF566D81;
        private int cAccent = 0xFF416A8B;
        private int cLine = 0xFFB9C7D4;
        private int cBar = 0xFFD8E1EA;
        private int cBarEdge = 0xFFAEBBCC;
        private int cSelected = 0xFFCBDCE9;

        /** 版式常量，单位是 u。1280×960 上 ×2 就是真机像素。 */
        private static final float META_H = 57.5f;
        private static final float META_PAD = 38.5f;
        private static final float META_FONT = 13f;
        private static final float PAGE_TOP = 16f;
        private static final float PAGE_SIDE = 27f;
        private static final float PAGE_BOTTOM = 17f;
        private static final float PAGE_PAD_X = 27f;
        private static final float PAGE_PAD_TOP = 22f;
        private static final float SPEAKER_FONT = 17f;
        private static final float BODY_FONT = 23f;
        private static final float BODY_MIN = 15f;
        private static final float SECONDARY_FONT = 15f;
        private static final float PREV_FONT = 14f;
        private static final float BAR_H = 77f;
        private static final float BAR_FONT = 13f;
        private static final float ICON = 20f;
        private static final float OPTION_H = 52f;
        private static final float OPTION_FONT = 18f;
        private static final float OPTION_GAP = 9f;

        private static final String[] BAR_LABELS = {"历史", "自动", "快进", "存读档", "菜单"};
        private static final String[] BAR_COMMANDS = {"history", "auto", "skip", "save", "menu"};
        private static final int[] BAR_ICONS = {0, 1, 2, 3, 4};
        /** 上屏开着面板时，底栏只剩这一格。 */
        private static final String[] BACK_LABELS = {"返回阅读"};
        private static final String[] BACK_COMMANDS = {"back"};
        private static final int[] BACK_ICONS = {5};

        private final GameActivity activity;
        private final Subscreen owner;
        private final TextPaint ink = new TextPaint(Paint.ANTI_ALIAS_FLAG);
        private final TextPaint quiet = new TextPaint(Paint.ANTI_ALIAS_FLAG);
        private final TextPaint accent = new TextPaint(Paint.ANTI_ALIAS_FLAG);
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint stroke = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint label = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF page = new RectF();
        private final RectF bodyBox = new RectF();
        private final RectF replay = new RectF();
        private final List<RectF> options = new ArrayList<>();
        private final RectF[] bar = new RectF[5];
        /** 顶栏最右的纸色圆点，点一下换配色。 */
        private final RectF themeDot = new RectF();
        /** 当前底栏用哪一组标签 / 指令 / 图标。阅读态五项，面板态一项。 */
        private String[] barLabels = BAR_LABELS;
        private String[] barCommands = BAR_COMMANDS;
        private int[] barIcons = BAR_ICONS;
        private int barCount = BAR_LABELS.length;
        private final List<String> choices = new ArrayList<>();
        private final Path path = new Path();

        private boolean accessible;
        private final List<String> accessibleNames=new ArrayList<>();
        private final List<Long> accessibleIds=new ArrayList<>();
        private final List<Boolean> accessibleFocus=new ArrayList<>();
        private String mode = "idle";
        /** 纸面主题：`auto` 色相染纸 / `classic` 固定雾蓝 / `night` 深色页。 */
        private String theme = "auto";
        /** 当前场景主色相，负值表示这帧没算出来（沿用上一次的纸色）。 */
        private float sceneHue = -1f;
        /** 当前场景平均亮度。留作夜景判定，暂时只透传。 */
        private float sceneLum = -1f;
        /**
         * 当前场景的「本色浓度」。灰蒙蒙的雨场不该被强行染成某个色相，
         * 夕阳和绿林才该真的把纸染暖染绿——强度跟着它走，而不是一律 1.0。
         */
        private float sceneChroma = -1f;
        private boolean recolored;
        private String recoloredTheme = "";
        private float recoloredHue = Float.NaN;
        private float recoloredChroma = Float.NaN;
        private String speaker = "";
        private String content = "";
        private String secondary = "";
        private String previous = "";
        private String chapter = "";
        private String date = "";
        private int reveal;
        private int total;
        private int selected = -1;
        /**
         * 已经点过一次、等第二次点确认的选项。掌机上「点一下就换分支」太危险，
         * 所以先点选中、再点确认——和方向键 + A 是同一个节奏。
         */
        private int armed = -1;
        /** 手指当前按下（尚未抬起确认）的选项行，-1 表示没有。 */
        private int pressIndex = -1;
        /** 按下时落在哪个工具键上，-1 表示不是工具键。 */
        private int pressBar = -1;
        private boolean pressReplay;
        /** 按下时落在右上角主题按钮上。 */
        private boolean pressTheme;
        /** 主题提示的起始时刻（uptimeMillis），0 表示还没点过。 */
        private long themeToastAt;
        private String themeToast = "";
        /** 正文滚动偏移：只有缩到最小字号仍放不下时才 > 0。 */
        private float scroll;
        /** 本帧可滚动的最大距离，由 {@link #drawReading} 算好后给手势用。 */
        private float maxScroll;
        private float touchDownY;
        private float touchLastY;
        /** 本次手势已判定为滚动：抬手时不要再当成「点正文推进」。 */
        private boolean dragging;
        /** 当前节点 id：换了一句就把滚动复位，不能让人停在上句的中间。 */
        private String lineId = "";
        /** 历史列表：`{说话人, 正文}`，最新在最前。 */
        private final List<String[]> historyRows = new ArrayList<>();
        private boolean historyOpen;
        /** 上屏发来的浮层状态序号。只在它变了的时候照做，本地点击才不会被覆盖。 */
        private int historySeq;
        private float historyScroll;
        private float historyMaxScroll;
        private final RectF historyBack = new RectF();
        /** 历史条目排版缓存：16 条每帧重建 StaticLayout，低端 SoC 会被 GC 拖住。 */
        private final List<StaticLayout> historyLayouts = new ArrayList<>();
        private final List<Float> historyHeights = new ArrayList<>();
        private int historyWidth = -1;
        private float historySize;
        private boolean historyDirty = true;
        private boolean skipping;
        private boolean automatic;
        private boolean cleanReading;
        private boolean noWindowAnimation;
        private long barUntil;
        private long barStart;
        private String notice = "等待游戏画面";
        private boolean validPanel;
        /**
         * 上屏打开面板时，下屏不该变成一张白纸——玩家刚才还在读。
         * 这里留住最后一帧阅读状态，面板期间原样回放并压一层纸色遮罩。
         */
        private boolean frozen;
        private String heldSpeaker = "";
        private String heldContent = "";
        private String heldSecondary = "";
        private String heldPrevious = "";
        private String heldChapter = "";
        private String heldDate = "";
        private int heldReveal;
        private int heldTotal;
        private int heldSelected = -1;

        /** 正文排版缓存：只有内容、可见字数、宽度、字号变化时才重建。 */
        private StaticLayout layout;
        private int layoutReveal = -1;
        private int layoutWidth = -1;
        private float layoutSize;
        private String layoutText = "";
        /** 副语言行的排版缓存，键少一半：它没有逐字进度。 */
        private StaticLayout secondaryLayout;
        private int secondaryWidth = -1;
        private float secondarySize;
        private String secondaryText = "";

        PanelView(GameActivity context, Subscreen owner) {
            super(context);
            this.activity = context;
            this.owner = owner;
            setBackgroundColor(cPaper);
            setClickable(true);
            ink.setColor(cInk);
            ink.setTypeface(Typeface.create("serif", Typeface.NORMAL));
            quiet.setColor(cMuted);
            quiet.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
            accent.setColor(cAccent);
            accent.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            label.setColor(cLine);
            label.setStyle(Paint.Style.STROKE);
        }

        /** 解析 Rust 推来的面板。字段名与 {@code dualscreen::Panel} 的 serde 重命名一一对应。 */
        void apply(String json) {
            try {
                JSONObject panel = new JSONObject(json);
                accessible=panel.optBoolean("a11yEnabled",false);
                accessibleNames.clear();accessibleIds.clear();accessibleFocus.clear();
                JSONArray rows=panel.optJSONArray("a11y");
                if(rows!=null)for(int i=0;i<rows.length();i++){
                    JSONObject node=rows.getJSONObject(i);accessibleNames.add(node.getString("text"));
                    accessibleIds.add(node.getLong("id"));accessibleFocus.add(node.optBoolean("focused",false));
                }
                if(accessible)setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                mode = panel.getString("m");
                speaker = panel.optString("spk", "");
                content = panel.optString("txt", "");
                secondary = panel.optString("ja", "");
                previous = panel.optString("pv", "");
                chapter = panel.optString("cd", "");
                date = panel.optString("dt", "");
                reveal = panel.optInt("rv", 0);
                total = panel.optInt("tt", 0);
                selected = panel.has("sel") && !panel.isNull("sel") ? panel.optInt("sel", -1) : -1;
                skipping = panel.optBoolean("sk", false);
                automatic = panel.optBoolean("au", false);
                cleanReading = panel.optBoolean("clean", false);
                noWindowAnimation = panel.optBoolean("noAnim", false);
                if (!cleanReading || !("story".equals(mode) || "choice".equals(mode))) {
                    barUntil = 0;
                }
                theme = panel.optString("th", theme);
                String nextLine = panel.optString("ln", "");
                if (!nextLine.equals(lineId)) {
                    lineId = nextLine;
                    armed = pressIndex = -1;
                    pressBar = -1;
                    scroll = 0f;
                    // 剧情往前走了：浮层里那几条已经过期，再开着会让人以为
                    // 自己停在旧的位置。用实体键推进时尤其明显。
                    if (historyOpen) {
                        historyOpen = false;
                        // 浮层的开关有一半由上屏的实体键发令，关的时候要回声一次，
                        // 否则下一份快照会把已经关掉的浮层又打开。
                        activity.subscreenTap("history:close");
                    }
                }
                // 场景色相可以缺席（标题、读盘点还没画过背景）；缺席时守住上一帧的纸色，
                // 别让下屏在转场中间闪一下默认蓝。
                if (panel.has("hu") && !panel.isNull("hu")) {
                    sceneHue = (float) panel.optDouble("hu", sceneHue);
                }
                if (panel.has("bl") && !panel.isNull("bl")) {
                    sceneLum = (float) panel.optDouble("bl", sceneLum);
                }
                // 本色浓度。键是 `cr`：`ch` 是选项数组，两者曾撞名，
                // 结果选项永远解析失败（JSON 里后写的浮点数把数组顶掉）。
                if (panel.has("cr") && !panel.isNull("cr")) {
                    sceneChroma = (float) panel.optDouble("cr", sceneChroma);
                }
                recolorIfNeeded();
                choices.clear();
                JSONArray list = panel.optJSONArray("ch");
                if (list != null) {
                    for (int i = 0; i < list.length(); i++) choices.add(list.optString(i, ""));
                }
                // 历史 20 Hz 推一次，内容却常常不变。逐条比一遍（最多 16 条）
                // 比每帧重建 16 个 StaticLayout 便宜得多。
                List<String[]> parsed = new ArrayList<>();
                JSONArray records = panel.optJSONArray("hs");
                if (records != null) {
                    for (int i = 0; i < records.length(); i++) {
                        JSONObject row = records.optJSONObject(i);
                        if (row == null) continue;
                        parsed.add(new String[]{row.optString("w", ""), row.optString("t", "")});
                    }
                }
                if (!sameRows(parsed, historyRows)) {
                    historyRows.clear();
                    historyRows.addAll(parsed);
                    historyDirty = true;
                }
                if (!"choice".equals(mode)) {
                    pressIndex = -1;
                    armed = -1;
                } else if (armed >= choices.size()) {
                    armed = -1;
                }
                boolean story = "story".equals(mode) || "choice".equals(mode);
                // 浮层开合：实体 SELECT / B 在上屏发令，这里按「序号」执行。
                // 只认序号变过的快照——触屏刚点开的浮层，不能被下一帧的旧状态按回去。
                int seq = panel.optInt("hn", 0);
                if (seq != historySeq) {
                    historySeq = seq;
                    if (panel.optBoolean("hv", false) && story) {
                        if (!historyOpen) historyScroll = 0f;
                        historyOpen = true;
                    } else {
                        historyOpen = false;
                    }
                }
                // 选项页与面板态本地也要收：那一刻玩家唯一该看的就是选项（或上屏的面板）。
                if (!story && historyOpen) {
                    historyOpen = false;
                    activity.subscreenTap("history:close");
                }
                if (story) {
                    frozen = false;
                    heldSpeaker = speaker;
                    heldContent = content;
                    heldSecondary = secondary;
                    heldPrevious = previous;
                    heldChapter = chapter;
                    heldDate = date;
                    heldReveal = reveal;
                    heldTotal = total;
                    heldSelected = selected;
                } else {
                    frozen = "menu".equals(mode) && !heldContent.isEmpty();
                }
                notice = noticeFor(mode);
                validPanel = !"idle".equals(mode);
            } catch (Exception error) {
                validPanel = false;
                owner.publish(WAITING);
                Log.w(TAG, "Invalid secondary frame", error);
            }
            invalidate();
        }

        private static boolean sameRows(List<String[]> a, List<String[]> b) {
            if (a.size() != b.size()) return false;
            for (int i = 0; i < a.size(); i++) {
                if (!a.get(i)[0].equals(b.get(i)[0]) || !a.get(i)[1].equals(b.get(i)[1])) return false;
            }
            return true;
        }

        private static String noticeFor(String mode) {
            if ("title".equals(mode)) return "CLANNAD";
            if ("menu".equals(mode)) return "上屏打开了面板";
            if ("idle".equals(mode)) return "";
            return "";
        }

        private float unit() {
            return Math.min(getWidth(), getHeight()) / 480f;
        }

        /* ------------------------------------------------------------------
         * 主题：纸色从场景色相里取，明度与对比度锁死。
         *
         * 不直接拿画面平均色当底色——黄昏场会把纸染成橙、绿走廊会把纸染成
         * 绿色卡片，立刻不像纸。这里只取**色相**，饱和度和明度都钉死，
         * 正文颜色再按对比度反解，换任何场景都不会掉到 4.5:1 以下。
         * ------------------------------------------------------------------ */

        private static double linear(double channel) {
            return channel <= 0.03928 ? channel / 12.92 : Math.pow((channel + 0.055) / 1.055, 2.4);
        }

        private static double relLum(int rgb) {
            return 0.2126 * linear(((rgb >> 16) & 0xFF) / 255.0)
                + 0.7152 * linear(((rgb >> 8) & 0xFF) / 255.0)
                + 0.0722 * linear((rgb & 0xFF) / 255.0);
        }

        private static int hueChannel(double p, double q, double t) {
            t = ((t % 1.0) + 1.0) % 1.0;
            double value = t < 1.0 / 6.0 ? p + (q - p) * 6.0 * t
                : t < 0.5 ? q
                : t < 2.0 / 3.0 ? p + (q - p) * (2.0 / 3.0 - t) * 6.0
                : p;
            return (int) Math.round(Math.max(0, Math.min(1, value)) * 255);
        }

        /** HSL → ARGB。色相 0..360，饱和/明度 0..1。 */
        private static int hsl(double hue, double saturation, double lightness) {
            hue = ((hue % 360.0) + 360.0) % 360.0 / 360.0;
            saturation = Math.max(0, Math.min(1, saturation));
            lightness = Math.max(0, Math.min(1, lightness));
            double q = lightness < 0.5
                ? lightness * (1 + saturation)
                : lightness + saturation - lightness * saturation;
            double p = 2 * lightness - q;
            return 0xFF000000
                | (hueChannel(p, q, hue + 1.0 / 3.0) << 16)
                | (hueChannel(p, q, hue) << 8)
                | hueChannel(p, q, hue - 1.0 / 3.0);
        }

        /**
         * 在给定色相/饱和度上找一档明度，使它与纸底的对比度刚好达到 {@code target}。
         *
         * <p>不按感觉挑颜色——换场景色相时凭感觉定的明度会掉到 3:1，
         * 而这里是反解出来的，任何色相都守得住。
         */
        private static int fitContrast(double hue, double saturation, int background, double target, int direction) {
            double backgroundLum = relLum(background);
            int best = direction > 0 ? 0xFFFFFFFF : 0xFF000000;
            for (int step = 0; step <= 90; step++) {
                double lightness = direction > 0 ? 0.08 + step * 0.01 : 0.92 - step * 0.01;
                if (lightness < 0.04 || lightness > 0.96) break;
                int candidate = hsl(hue, saturation, lightness);
                double lum = relLum(candidate);
                double ratio = (Math.max(lum, backgroundLum) + 0.05) / (Math.min(lum, backgroundLum) + 0.05);
                best = candidate;
                if (ratio >= target) return candidate;
            }
            return best;
        }

        /** 纸的固有色。没有一张纸是纯白的，暖一点才像纤维，也才压得住偏冷的色相。 */
        private static final int ALBEDO = 0xFFFAF8F3;
        /**
         * 光锚点的饱和度：先把色相落在一个「确实是彩色」的位置，再按 chroma 往白里拉。
         * 用 S=1 当锚点会让绿变成薄荷、橙变成褐——那是滤片，不是光。
         */
        private static final double ANCHOR_SATURATION = 0.60;

        /** sRGB 通道（0..255）→ 线性光。相对亮度那套用的是 0..1，别混。 */
        private static double toLinear(double channel) {
            double value = channel / 255.0;
            return value <= 0.04045 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4);
        }

        /** 线性光 → sRGB 通道（0..255）。 */
        private static int encodeChannel(double value) {
            value = Math.max(0, Math.min(1, value));
            double out = value <= 0.0031308 ? value * 12.92 : 1.055 * Math.pow(value, 1 / 2.4) - 0.055;
            return (int) Math.round(out * 255);
        }

        private static final double[] LUM_WEIGHTS = {0.2126, 0.7152, 0.0722};

        /**
         * 把「纸的固有色」乘上一盏环境光，再把明度归一到这一层的目标。
         *
         * <p>旧版是直接 HSL 出一个纸色：色相换成场景的，饱和度与明度钉死。
         * 结果整块屏只有一个色相、一个明度——纸页、外围、底栏几乎同色，
         * 看着像盖了一张彩色滤片，而不是一张纸压在某样东西上。
         *
         * <p>这里是乘法：绿光下纸偏绿，但固有色里的暖黄还在，不会变成薄荷绿；
         * 归一那一步保证任何色相都不会偏暗——橙光直乘会发褐，正是要避开的。
         * 顺带一个真实世界的事实：同一个色相，亮面更接近白、暗面更显色。
         *
         * @param chroma 这盏光有多显色，0 是纯白光。
         * @param target 这一层的目标相对亮度。层级靠它排，不靠色相。
         */
        private static int lit(double hue, double chroma, double target) {
            int pure = hsl(hue, ANCHOR_SATURATION, 0.5);
            double[] channel = new double[3];
            double luminance = 0;
            for (int i = 0; i < 3; i++) {
                int shift = 16 - i * 8;
                double albedo = toLinear((ALBEDO >> shift) & 0xFF);
                double light = toLinear((pure >> shift) & 0xFF);
                channel[i] = albedo * (1 - chroma * (1 - light));
                luminance += LUM_WEIGHTS[i] * channel[i];
            }
            double scale = luminance > 1e-6 ? target / luminance : 1;
            return 0xFF000000
                | (encodeChannel(channel[0] * scale) << 16)
                | (encodeChannel(channel[1] * scale) << 8)
                | encodeChannel(channel[2] * scale);
        }

        /**
         * 场景本色浓度 → 这层纸被染多少。0.18 以下当无彩色处理（雨、雾、夜景），
         * 0.53 以上给满。灰场不染不是偷懒：雨天的纸本来就该是灰白的。
         */
        private double tintStrength() {
            double chroma = sceneChroma >= 0 ? sceneChroma : 0.40;
            return Math.max(0.0, Math.min(1.0, (chroma - 0.18) / 0.35));
        }

        /** 主题或场景色相变了才重算；也顺带让两个排版缓存失效（Span 颜色写在里面）。 */
        private void recolorIfNeeded() {
            if (recolored && theme.equals(recoloredTheme) && sceneHue == recoloredHue
                && sceneChroma == recoloredChroma) {
                return;
            }
            snapshotChrome(fromChrome);
            recolored = true;
            recoloredTheme = theme;
            recoloredHue = sceneHue;
            recoloredChroma = sceneChroma;
            recolor();
            snapshotChrome(toChrome);
            boolean same = true;
            for (int i = 0; i < CHROME_SLOTS; i++) {
                if (fromChrome[i] != toChrome[i]) {
                    same = false;
                    break;
                }
            }
            // 切场景时纸色直接跳会很硬——背景还在淡入，纸先「啪」一下更显眼。
            // 420ms 过渡只混纸与底栏；正文颜色换得快，插值反而像在闪。
            recoloring = !same;
            if (recoloring) {
                recolorAt = SystemClock.uptimeMillis();
                postInvalidateOnAnimation();
            }
            layoutReveal = -1;
            secondaryText = "";
        }

        private static final int CHROME_SLOTS = 9;
        private final int[] fromChrome = new int[CHROME_SLOTS];
        private final int[] toChrome = new int[CHROME_SLOTS];
        private long recolorAt;
        private boolean recoloring;

        private void snapshotChrome(int[] into) {
            into[0] = cPaper;
            into[1] = cPaper2;
            into[2] = cSheet;
            into[3] = cSheet2;
            into[4] = cSheetEdge;
            into[5] = cLine;
            into[6] = cBar;
            into[7] = cBarEdge;
            into[8] = cSelected;
        }

        /** 按进度把九块「纸与底栏」的颜色从起点混到终点。 */
        private void blendChrome(float progress) {
            for (int i = 0; i < CHROME_SLOTS; i++) {
                int a = fromChrome[i];
                int b = toChrome[i];
                int r = (int) (((a >> 16) & 0xFF) * (1 - progress) + ((b >> 16) & 0xFF) * progress);
                int g = (int) (((a >> 8) & 0xFF) * (1 - progress) + ((b >> 8) & 0xFF) * progress);
                int bl = (int) ((a & 0xFF) * (1 - progress) + (b & 0xFF) * progress);
                int mixed = 0xFF000000 | (r << 16) | (g << 8) | bl;
                switch (i) {
                    case 0: cPaper = mixed; break;
                    case 1: cPaper2 = mixed; break;
                    case 2: cSheet = mixed; break;
                    case 3: cSheet2 = mixed; break;
                    case 4: cSheetEdge = mixed; break;
                    case 5: cLine = mixed; break;
                    case 6: cBar = mixed; break;
                    case 7: cBarEdge = mixed; break;
                    default: cSelected = mixed; break;
                }
            }
        }

        private void recolor() {
            if ("classic".equals(theme)) {
                // 固定雾蓝：本体那张卡片的原色，色弱或不喜欢动态色时用它。
                cPaper = 0xFFE5EBF1;
                cPaper2 = 0xFFC9D5E2;
                cSheet = 0xFFEEF2F6;
                cSheet2 = 0xFFE7EDF3;
                cSheetEdge = 0xFFC9D5DD;
                cInk = 0xFF293F53;
                cUnread = 0xFFA3B3C4;
                cMuted = 0xFF566D81;
                cAccent = 0xFF416A8B;
                cLine = 0xFFB9C7D4;
                cBar = 0xFFD8E1EA;
                cBarEdge = 0xFFAEBBCC;
                cSelected = 0xFFCBDCE9;
                return;
            }
            // 没有场景色（标题、读盘中）时回到本体蓝，而不是某个随机色。
            double hue = sceneHue >= 0 ? sceneHue : 214;
            boolean dark = "night".equals(theme);
            if (dark) {
                int sheet = hsl(hue, 0.13, 0.19);
                cSheet = sheet;
                cSheet2 = hsl(hue, 0.13, 0.165);
                cSheetEdge = hsl(hue, 0.13, 0.30);
                cPaper = hsl(hue, 0.13, 0.145);
                cPaper2 = hsl(hue, 0.13, 0.105);
                cInk = fitContrast(hue, 0.05, sheet, 9.0, +1);
                cMuted = fitContrast(hue, 0.10, sheet, 5.5, +1);
                cAccent = fitContrast(hue, 0.36, sheet, 5.0, +1);
                cUnread = fitContrast(hue, 0.08, sheet, 2.6, +1);
                cLine = hsl(hue, 0.13, 0.32);
                cBar = hsl(hue, 0.13, 0.14);
                cBarEdge = hsl(hue, 0.13, 0.28);
                cSelected = hsl(hue, 0.30, 0.28);
                return;
            }
            // 色相染纸：纸有固有色，场景只提供「这盏光是什么色」。
            // 层级靠明度排——纸页最亮（像被灯照着）、底栏介于中间、外围是压暗的桌面。
            // 旧版三层都钉在 0.86~0.915，等于没有层级，才会看着像一块色板。
            double t = tintStrength();
            double sheetChroma = 0.030 + 0.045 * t;   // 纸页：只染一丝，白纸要还是白纸
            double deskChroma = 0.140 + 0.080 * t;    // 外围：颜色主要住在这里
            int sheet = lit(hue, sheetChroma, 0.885);
            cSheet = sheet;
            cSheet2 = lit(hue, sheetChroma * 1.30, 0.855);
            cSheetEdge = lit(hue, deskChroma * 1.15, 0.780);
            cPaper = lit(hue, deskChroma, 0.735);
            cPaper2 = lit(hue, deskChroma * 1.25, 0.665);
            // 正文刻意保持近中性：纸染绿了，字再染绿就成了「绿纸绿笔」，
            // 可读性会往下掉。只让 accent 跟着主题走，因为它是指示色。
            cInk = fitContrast(hue, 0.05, sheet, 8.0, -1);
            cMuted = fitContrast(hue, 0.10, sheet, 5.0, -1);
            cAccent = fitContrast(hue, 0.38, sheet, 4.8, -1);
            cUnread = fitContrast(hue, 0.08, sheet, 2.4, -1);
            cLine = lit(hue, deskChroma * 0.95, 0.640);
            cBar = lit(hue, deskChroma * 0.80, 0.800);
            cBarEdge = lit(hue, deskChroma * 1.15, 0.700);
            cSelected = lit(hue, deskChroma * 1.55, 0.845);
        }

        @Override
        protected void onWindowVisibilityChanged(int visibility) {
            super.onWindowVisibilityChanged(visibility);
            if (owner != null && owner.view == this && visibility != VISIBLE) {
                owner.publish(WAITING);
            }
        }

        @Override
        protected void onDraw(Canvas canvas) {
            if (owner.view != this) return;
            try {
                if(accessible){drawAccessiblePanel(canvas);owner.publish("choice".equals(mode)?CHOICES:READING);return;}
                drawPanel(canvas);
                boolean visible = isShown() && getWindowVisibility() == VISIBLE
                    && getWidth() > 0 && getHeight() > 0;
                int drawn = options.size();
                for (RectF box : options) {
                    if (box.top < 0 || box.bottom > barTop || box.isEmpty()) drawn--;
                }
                owner.publish(frameState(visible, validPanel, "choice".equals(mode), choices.size(), drawn));
            } catch (RuntimeException failure) {
                owner.publish(WAITING);
                post(() -> { if (owner.view == this) owner.dismiss(); });
                Log.w(TAG, "Secondary frame failed", failure);
            }
        }

        private float accessibleRowHeight(){return(getHeight()-48f*unit())/6f;}
        private void drawAccessiblePanel(Canvas canvas){
            canvas.drawColor(cPaper);ink.setColor(cInk);ink.setTextSize(16f*unit());
            canvas.drawText("CLANNAD",16f*unit(),28f*unit(),ink);
            float height=accessibleRowHeight(),top=48f*unit();
            for(int i=0;i<accessibleNames.size();i++){
                float y=top+i*height;
                if(accessibleFocus.get(i)){fill.setColor(cSelected);canvas.drawRect(0,y,getWidth(),y+height,fill);
                    fill.setColor(cAccent);canvas.drawRect(0,y,3f*unit(),y+height,fill);}
                ink.setTextSize(17f*unit());String name=accessibleNames.get(i);
                StaticLayout text=StaticLayout.Builder.obtain(name,0,name.length(),ink,Math.max(1,getWidth()-(int)(32f*unit())))
                    .setMaxLines(3).setIncludePad(false).build();
                canvas.save();canvas.translate(16f*unit(),y+8f*unit());text.draw(canvas);canvas.restore();
            }
        }
        private boolean accessibleTouch(MotionEvent event){
            int action=event.getActionMasked(),changed=event.getActionIndex();
            for(int i=0;i<event.getPointerCount();i++){
                if(action!=MotionEvent.ACTION_MOVE&&action!=MotionEvent.ACTION_CANCEL&&i!=changed)continue;
                int phase=action==MotionEvent.ACTION_DOWN||action==MotionEvent.ACTION_POINTER_DOWN?0
                    :action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_POINTER_UP?2
                    :action==MotionEvent.ACTION_CANCEL?3:1;
                int row=(int)Math.floor((event.getY(i)-48f*unit())/accessibleRowHeight());
                long target=row>=0&&row<accessibleIds.size()?accessibleIds.get(row):0;
                GameActivity.accessibilitySubscreenTouch(event.getPointerId(i),phase,event.getX(i)*1280f/Math.max(1,getWidth()),
                    event.getY(i)*720f/Math.max(1,getHeight()),target);
            }
            return true;
        }
        private void drawPanel(Canvas canvas) {
            int width = getWidth();
            int height = getHeight();
            if (width == 0 || height == 0) return;
            float u = unit();

            if (recoloring) {
                long elapsed = SystemClock.uptimeMillis() - recolorAt;
                float progress = Math.min(1f, elapsed / 420f);
                blendChrome(progress);
                if (progress >= 1f) recoloring = false;
                else postInvalidateOnAnimation();
            }

            // 纸面背景：左上浅、右下略深，避免一整块死色。
            fill.setShader(new LinearGradient(0, 0, width, height, cPaper, cPaper2, Shader.TileMode.CLAMP));
            canvas.drawRect(0, 0, width, height, fill);
            fill.setShader(null);

            if (historyOpen) {
                // 历史是下屏自己的浮层：上屏继续演，玩家在下面往回翻。
                // 这条路径不碰 Rust 的 View，也不占上屏的历史面板。
                options.clear();
                resetBar(BAR_LABELS, BAR_COMMANDS, BAR_ICONS);
                drawHistory(canvas, width, height, u);
                return;
            }

            if (!"story".equals(mode) && !"choice".equals(mode)) {
                // 命中区必须一起清掉：留着上一帧的矩形，切到面板后再点
                // 会命中已经不在屏幕上的那几行。
                options.clear();
                resetBar(BACK_LABELS, BACK_COMMANDS, BACK_ICONS);
                if (!frozen) {
                    barTop = 0f;
                    drawNotice(canvas, width, height, u);
                    return;
                }
                // 回放最后一帧阅读状态，再盖一层遮罩：面板开在上屏，下屏不该闪成白纸。
                speaker = heldSpeaker;
                content = heldContent;
                secondary = heldSecondary;
                previous = heldPrevious;
                chapter = heldChapter;
                date = heldDate;
                reveal = heldReveal;
                total = heldTotal;
                selected = heldSelected;
                choices.clear();
                drawMeta(canvas, width, u);
                drawPage(canvas, width, height, u);
                drawReading(canvas, u);
                drawBar(canvas, width, height, u);
                // 遮罩本身也得跟纸色走：写死一层浅灰蓝，在绿纸或夜间主题上会是一块膏药。
                fill.setColor((cPaper & 0x00FFFFFF) | 0x7A000000);
                canvas.drawRect(0, 0, width, height, fill);
                drawFrozenTag(canvas, width, height, u);
                return;
            }

            resetBar(BAR_LABELS, BAR_COMMANDS, BAR_ICONS);
            drawMeta(canvas, width, u);
            drawPage(canvas, width, height, u);
            drawReading(canvas, u);
            // 留住正文和选项的位置。resetBar 已清除上一帧的按钮命中区。
            barTop = height - BAR_H * u;
            if (cleanReading) {
                long now = SystemClock.uptimeMillis();
                long remaining = barUntil - now;
                if (barUntil == 0 || remaining <= (noWindowAnimation ? 0 : -200)) {
                    if (automatic || skipping) {
                        String status = skipping ? "快进中" : "自动阅读";
                        accent.setColor(cAccent);
                        accent.setTextSize(BAR_FONT * u);
                        canvas.drawText(status, width - META_PAD * u - accent.measureText(status),
                                height - 24f * u, accent);
                    }
                    return;
                }
                float t = noWindowAnimation ? 1f : Math.min(1f, Math.min(
                        (now - barStart) / 200f, 1f + remaining / 200f));
                if (t < 1f || remaining == 0) {
                    int layer = canvas.saveLayerAlpha(0, barTop, width, height, Math.round(255f * t));
                    canvas.translate(0, (1f - t) * 10f * u);
                    drawBar(canvas, width, height, u);
                    canvas.restoreToCount(layer);
                    if (remaining <= 0 || t < 0.5f) resetBar(BAR_LABELS, BAR_COMMANDS, BAR_ICONS);
                    postInvalidateOnAnimation();
                    return;
                }
            }
            drawBar(canvas, width, height, u);
        }

        private float barTop;
        /** 顶栏实际高度：没有章节也没有日期时压成 0，别留一条空横线。 */
        private float metaH;

        /**
         * 顶栏：左边章节、右边日期，最右一个纸色小圆点用来换配色。
         *
         * <p>顶栏**始终**保留高度，因为主题按钮需要一个固定的落点；没有章节
         * 日期时不画那条分隔线——空横线才是 P0 当时被挑出来的问题。
         */
        private void drawMeta(Canvas canvas, int width, float u) {
            boolean hasMeta = !chapter.isEmpty() || !date.isEmpty();
            // 没有章节/日期时只留一条够放主题按钮的窄条——空出一整条 115px
            // 的顶栏，正文看着会像被人从上面削掉一块。
            metaH = (hasMeta ? META_H : 30f) * u;
            float baseline = META_H * u * 0.62f;
            accent.setTextSize(META_FONT * u);
            accent.setColor(cMuted);
            accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));

            // 主题按钮：一块纸色小圆点，点一下在 自动 / 雾蓝 / 夜间 之间走一格。
            float radius = 11f * u;
            float cx = width - META_PAD * u - radius;
            float cy = metaH * 0.5f;
            themeDot.set(cx - radius, cy - radius, cx + radius, cy + radius);
            fill.setColor(cPaper);
            canvas.drawCircle(cx, cy, radius, fill);
            stroke.setColor(cSheetEdge);
            stroke.setStrokeWidth(Math.max(1f, u / 2f));
            stroke.setStyle(Paint.Style.STROKE);
            canvas.drawCircle(cx, cy, radius, stroke);
            // 圆点里填的就是「当前场景色相」：它既能当图标让人发现这里能点，
            // 也直接告诉玩家下屏现在取到什么色。
            float sample = sceneHue >= 0 ? sceneHue : 214;
            fill.setColor(hsl(sample, "night".equals(theme) ? 0.34 : 0.44,
                "night".equals(theme) ? 0.66 : 0.56));
            canvas.drawCircle(cx, cy, radius * 0.44f, fill);
            // 点过之后给一条短提示：圆点本身没有文字，不说一句没人知道能按。
            long age = SystemClock.uptimeMillis() - themeToastAt;
            if (age >= 0 && age < 1500 && !themeToast.isEmpty()) {
                accent.setTextSize(12f * u);
                accent.setColor(cMuted);
                accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
                float textWidth = accent.measureText(themeToast);
                float pad = 11f * u;
                float height = 27f * u;
                float left = cx - radius - 10f * u - textWidth - pad * 2f;
                RectF pill = new RectF(left, cy - height * 0.5f, left + textWidth + pad * 2f,
                    cy + height * 0.5f);
                fill.setColor(cPaper);
                canvas.drawRect(pill, fill);
                stroke.setColor(cSheetEdge);
                stroke.setStrokeWidth(Math.max(1f, u / 2f));
                stroke.setStyle(Paint.Style.STROKE);
                canvas.drawRect(pill, stroke);
                canvas.drawText(themeToast, pill.left + pad,
                    pill.centerY() - (accent.ascent() + accent.descent()) * 0.5f, accent);
            }

            if (!hasMeta) return;
            if (!chapter.isEmpty()) {
                canvas.drawText(chapter, META_PAD * u, baseline, accent);
            } else {
                canvas.drawText(date, META_PAD * u, baseline, accent);
            }
            if (!chapter.isEmpty() && !date.isEmpty()) {
                float right = themeDot.left - 14f * u - accent.measureText(date);
                canvas.drawText(date, right, baseline, accent);
            }
            label.setColor(cLine);
            label.setStrokeWidth(Math.max(1f, u / 2f));
            canvas.drawLine(META_PAD * u, META_H * u, width - META_PAD * u, META_H * u, label);
        }

        /** 那张纸。空白靠它变成「版面」。 */
        private void drawPage(Canvas canvas, int width, int height, float u) {
            float top = metaH + PAGE_TOP * u;
            float bottom = height - BAR_H * u - PAGE_BOTTOM * u;
            page.set(PAGE_SIDE * u, top, width - PAGE_SIDE * u, bottom);

            // 纸投在桌面上的影子。没有它，纸页就是贴在屏上的一块色块；
            // 偏右下一点，因为光从来不是从正上方来的。
            float shadow = 7f * u;
            fill.setShader(new LinearGradient(0, page.bottom, 0, page.bottom + shadow,
                0x38000000, 0x00000000, Shader.TileMode.CLAMP));
            canvas.drawRect(page.left + 2f * u, page.bottom,
                page.right + 3f * u, page.bottom + shadow, fill);
            fill.setShader(null);

            // 纸面本身也吃光：上缘亮、下缘暗一线。一整块死色才像塑料。
            fill.setShader(new LinearGradient(0, page.top, 0, page.bottom,
                cSheet, cSheet2, Shader.TileMode.CLAMP));
            canvas.drawRect(page, fill);
            fill.setShader(null);

            stroke.setColor(cSheetEdge);
            stroke.setStrokeWidth(Math.max(1f, u / 2f));
            stroke.setStyle(Paint.Style.STROKE);
            canvas.drawRect(page, stroke);

            // 上缘一道受光的亮边：纸是压着桌面的，朝光那一面会先亮起来。
            label.setColor(cSheet);
            label.setStyle(Paint.Style.STROKE);
            label.setStrokeWidth(Math.max(1f, u));
            canvas.drawLine(page.left, page.top, page.right, page.top, label);
        }

        private void drawReading(Canvas canvas, float u) {
            float left = page.left + PAGE_PAD_X * u;
            float right = page.right - PAGE_PAD_X * u;
            float top = page.top + PAGE_PAD_TOP * u;

            // 角色名 + 重听。旁白不画名字，也不空出一行。
            float nameLine = SPEAKER_FONT * u * 1.45f;
            if (!speaker.isEmpty()) {
                fill.setColor(cAccent);
                canvas.drawRect(left, top + nameLine * 0.12f, left + 2.5f * u, top + nameLine * 0.88f, fill);
                accent.setColor(cAccent);
                accent.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
                accent.setTextSize(SPEAKER_FONT * u);
                float baseline = top + nameLine * 0.5f - (accent.ascent() + accent.descent()) * 0.5f;
                canvas.drawText(speaker, left + 9f * u, baseline, accent);
                if ("story".equals(mode)) {
                    // 重听只在人物对白出现：旁白没有配音，按钮点了也只会静默。
                    String text = "▷ 重听";
                    accent.setTextSize(13f * u);
                    accent.setColor(cAccent);
                    float w = accent.measureText(text);
                    replay.set(right - w - 6f * u, top, right, top + nameLine);
                    canvas.drawText(text, replay.left + 6f * u, baseline, accent);
                } else {
                    replay.setEmpty();
                }
            } else {
                replay.setEmpty();
            }
            float bodyTop = top + nameLine + 17f * u;

            // 上一句与推进箭头压在纸底，正文从顶上排——位置固定，换行时不跳。
            float prevHeight = PREV_FONT * u * 2.6f;
            bodyBox.set(left, bodyTop, right, page.bottom - prevHeight);

            float size = BODY_FONT * u;
            float lineHeight = size * 1.68f;
            // 长句优先缩字号（最多缩到 15u）：真机上宁可小一点，
            // 也不要溢出纸面压住上一句。缩到底还放不下才按框裁掉。
            while (true) {
                ensureLayout((int) bodyBox.width(), size, lineHeight);
                if (layout.getHeight() <= bodyBox.height() || size <= BODY_MIN * u) break;
                size -= 0.5f * u;
                lineHeight = size * 1.68f;
            }

            // 日文副行先排版，滚动区高度要把它算进去。
            float ssize = SECONDARY_FONT * u;
            boolean hasSecondary = !secondary.isEmpty();
            if (hasSecondary && (secondaryLayout == null || secondaryWidth != (int) bodyBox.width()
                    || secondarySize != ssize || !secondary.equals(secondaryText))) {
                quiet.setTextSize(ssize);
                quiet.setColor(cMuted);
                quiet.setTypeface(Typeface.create("serif", Typeface.NORMAL));
                secondaryLayout = StaticLayout.Builder
                        .obtain(secondary, 0, secondary.length(), quiet, Math.max(1, (int) bodyBox.width()))
                        .setLineSpacing(0f, 1.5f)
                        .setIncludePad(false)
                        .build();
                secondaryWidth = (int) bodyBox.width();
                secondarySize = ssize;
                secondaryText = secondary;
            }
            float after = layout.getHeight();
            float secondaryTop = hasSecondary ? after + 9f * u : after;
            float contentHeight = hasSecondary ? secondaryTop + secondaryLayout.getHeight() : after;

            // 缩到 15u 还放不下才允许滚动：CLANNAD 九成是短句，常规剧情里
            // 这块永远是 0，不会在玩家不知道的情况下把正文藏起来。
            maxScroll = Math.max(0f, contentHeight - bodyBox.height());
            if (scroll > maxScroll) scroll = maxScroll;
            if (scroll < 0) scroll = 0f;

            canvas.save();
            // 裁剪用屏幕绝对坐标，位移只作用于内容——滚动时纸页边框不能跟着动。
            canvas.clipRect(bodyBox.left, bodyBox.top, bodyBox.right, bodyBox.bottom);
            canvas.translate(bodyBox.left, bodyBox.top - scroll);
            layout.draw(canvas);
            if (hasSecondary) {
                canvas.save();
                canvas.translate(0, secondaryTop);
                secondaryLayout.draw(canvas);
                canvas.restore();
            }
            canvas.restore();

            if (maxScroll > 0) {
                // 一条细滚动条：告诉玩家底下还有字，不然他只会以为被裁了。
                float trackTop = bodyBox.top + 6f * u;
                float trackBottom = bodyBox.bottom - 6f * u;
                float thumb = Math.max(28f * u,
                    (trackBottom - trackTop) * (bodyBox.height() / contentHeight));
                float travel = (trackBottom - trackTop) - thumb;
                float y = trackTop + (maxScroll > 0 ? travel * (scroll / maxScroll) : 0f);
                fill.setColor(cLine);
                canvas.drawRoundRect(new RectF(bodyBox.right - 3f * u, y, bodyBox.right, y + thumb),
                    1.5f * u, 1.5f * u, fill);
            }

            if (!choices.isEmpty()) {
                drawOptions(canvas, u);
            } else if (!previous.isEmpty()) {
                // 纸底的细线，视觉上把「正文」和「上一句」分开。
                label.setColor(cLine);
                label.setStrokeWidth(Math.max(1f, u / 2f));
                canvas.drawLine(left, page.bottom - prevHeight, right, page.bottom - prevHeight, label);
                drawPrevious(canvas, u);
            }
        }

        private void drawPrevious(Canvas canvas, float u) {
            float left = page.left + PAGE_PAD_X * u;
            float right = page.right - PAGE_PAD_X * u;
            float baseline = page.bottom - PREV_FONT * u * 0.9f;
            quiet.setTextSize(PREV_FONT * u);
            quiet.setColor(cMuted);
            quiet.setTypeface(Typeface.create("serif", Typeface.NORMAL));
            float room = right - left - 30f * u;
            String text = "上一句 · " + previous;
            CharSequence clipped = TextUtils.ellipsize(text, quiet, room, TextUtils.TruncateAt.END);
            canvas.drawText(clipped.toString(), left, baseline, quiet);

            // 推进箭头：靠右、贴着纸底，和阅读方向一致。
            float cx = right - 8f * u;
            float cy = baseline - PREV_FONT * u * 0.3f;
            path.reset();
            path.moveTo(cx - 5f * u, cy - 2f * u);
            path.lineTo(cx, cy + 3f * u);
            path.lineTo(cx + 5f * u, cy - 2f * u);
            label.setColor(cAccent);
            label.setStyle(Paint.Style.STROKE);
            label.setStrokeWidth(2f * u);
            label.setStrokeCap(Paint.Cap.ROUND);
            label.setStrokeJoin(Paint.Join.ROUND);
            canvas.drawPath(path, label);
            label.setStrokeCap(Paint.Cap.BUTT);
            label.setStrokeJoin(Paint.Join.MITER);
        }

        /**
         * 选项卡片。高度至少 52u（1280×960 上是 104px），按得准比排得密重要。
         */
        private void drawOptions(Canvas canvas, float u) {
            float left = page.left + PAGE_PAD_X * u;
            float right = page.right - PAGE_PAD_X * u;
            float height = OPTION_H * u;
            float gap = OPTION_GAP * u;
            float totalHeight = choices.size() * height + (choices.size() - 1) * gap;
            float top = Math.max(bodyBox.top + layout.getHeight() + 20f * u,
                page.bottom - 16f * u - totalHeight);
            options.clear();
            for (int i = 0; i < choices.size(); i++) {
                RectF box = new RectF(left, top + i * (height + gap), right, top + i * (height + gap) + height);
                options.add(box);
                boolean active = i == armed || (armed < 0 && i == selected) || i == pressIndex;
                if (active) {
                    fill.setColor(cSelected);
                    canvas.drawRect(box, fill);
                }
                stroke.setColor(active ? cAccent : cLine);
                stroke.setStrokeWidth((active ? 1.5f : 1f) * u);
                stroke.setStyle(Paint.Style.STROKE);
                canvas.drawRect(box, stroke);
                if (active) {
                    fill.setColor(cAccent);
                    canvas.drawRect(box.left, box.top + 8f * u, box.left + 2.5f * u, box.bottom - 8f * u, fill);
                }
                accent.setColor(cInk);
                accent.setTypeface(active
                    ? Typeface.create("sans-serif-medium", Typeface.NORMAL)
                    : Typeface.create("sans-serif", Typeface.NORMAL));
                accent.setTextSize(OPTION_FONT * u);
                float baseline = box.centerY() - (accent.ascent() + accent.descent()) * 0.5f;
                CharSequence text = TextUtils.ellipsize(choices.get(i), accent,
                    box.width() - 34f * u, TextUtils.TruncateAt.END);
                canvas.drawText(text.toString(), box.left + 17f * u, baseline, accent);
            }
        }

        /**
         * 底栏。阅读态五格；上屏开着面板时只剩一个「返回」——
         * 那时下屏已经冻结，五个入口按下去全是陷阱，不如只留一条退路。
         */
        private void drawBar(Canvas canvas, int width, int height, float u) {
            float top = height - BAR_H * u;
            barTop = top;
            fill.setColor(cBar);
            canvas.drawRect(0, top, width, height, fill);
            label.setColor(cBarEdge);
            label.setStrokeWidth(Math.max(1f, u / 2f));
            canvas.drawLine(0, top, width, top, label);

            float cell = width / (float) barCount;
            for (int i = 0; i < barCount; i++) {
                if (i >= bar.length) break;
                RectF rect = new RectF(i * cell, top, (i + 1) * cell, height);
                bar[i] = rect;
                boolean active = ("auto".equals(barCommands[i]) && automatic)
                    || ("skip".equals(barCommands[i]) && skipping);
                if (active) {
                    fill.setColor(cSelected);
                    canvas.drawRect(rect, fill);
                }
                if (i > 0) {
                    label.setColor(cBarEdge);
                    canvas.drawLine(rect.left, top + 13f * u, rect.left, height - 13f * u, label);
                }
                float color = active ? cAccent : cInk;
                float cx = rect.centerX();
                drawIcon(canvas, barIcons[i], cx, top + 26f * u, ICON * u, color);

                accent.setColor((int) color);
                accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
                accent.setTextSize(BAR_FONT * u);
                float baseline = height - 17f * u;
                float w = accent.measureText(barLabels[i]);
                canvas.drawText(barLabels[i], cx - w * 0.5f, baseline, accent);
            }
        }

        /** 清空其余格子的命中矩形，避免点到底栏空白还命中上一帧的键。 */
        private void resetBar(String[] labels, String[] commands, int[] icons) {
            barLabels = labels;
            barCommands = commands;
            barIcons = icons;
            barCount = labels.length;
            for (int i = 0; i < bar.length; i++) bar[i] = null;
        }

        /** 五个图标直接画路径，不引资源：包体里不放位图，也不会被缩放糊掉。 */
        private void drawIcon(Canvas canvas, int index, float cx, float cy, float size, float color) {
            float s = size * 0.5f;
            label.setStyle(Paint.Style.STROKE);
            label.setColor((int) color);
            label.setStrokeWidth(Math.max(1.4f, size * 0.085f));
            label.setStrokeCap(Paint.Cap.ROUND);
            label.setStrokeJoin(Paint.Join.ROUND);
            path.reset();
            switch (index) {
                case 0: // 历史：一个干净的钟面，指针朝上偏右
                    path.addOval(new RectF(cx - s * 0.88f, cy - s * 0.88f,
                        cx + s * 0.88f, cy + s * 0.88f), Path.Direction.CW);
                    canvas.drawPath(path, label);
                    path.reset();
                    path.moveTo(cx, cy - s * 0.5f);
                    path.lineTo(cx, cy);
                    path.lineTo(cx + s * 0.42f, cy + s * 0.2f);
                    canvas.drawPath(path, label);
                    break;
                case 1: // 自动：播放
                    path.moveTo(cx - s * 0.55f, cy - s * 0.8f);
                    path.lineTo(cx + s * 0.85f, cy);
                    path.lineTo(cx - s * 0.55f, cy + s * 0.8f);
                    path.close();
                    label.setStyle(Paint.Style.FILL);
                    canvas.drawPath(path, label);
                    break;
                case 2: // 快进：双三角
                    for (int k = 0; k < 2; k++) {
                        float x = cx - s * 0.9f + k * s * 0.9f;
                        path.moveTo(x, cy - s * 0.75f);
                        path.lineTo(x + s * 0.85f, cy);
                        path.lineTo(x, cy + s * 0.75f);
                        path.close();
                    }
                    label.setStyle(Paint.Style.FILL);
                    canvas.drawPath(path, label);
                    break;
                case 3: // 存读档：软盘
                    path.addRect(cx - s * 0.85f, cy - s * 0.85f, cx + s * 0.85f, cy + s * 0.85f, Path.Direction.CW);
                    canvas.drawPath(path, label);
                    canvas.drawLine(cx - s * 0.35f, cy - s * 0.85f, cx - s * 0.35f, cy - s * 0.2f, label);
                    canvas.drawLine(cx + s * 0.4f, cy - s * 0.85f, cx + s * 0.4f, cy - s * 0.2f, label);
                    path.reset();
                    path.addRect(cx - s * 0.5f, cy + s * 0.2f, cx + s * 0.5f, cy + s * 0.85f, Path.Direction.CW);
                    canvas.drawPath(path, label);
                    break;
                case 4: // 菜单：三横
                    for (int k = -1; k <= 1; k++) {
                        canvas.drawLine(cx - s * 0.85f, cy + k * s * 0.55f,
                            cx + s * 0.85f, cy + k * s * 0.55f, label);
                    }
                    break;
                case 5: // 返回：左向箭头，箭杆收在折线开口里
                    path.moveTo(cx + s * 0.5f, cy - s * 0.62f);
                    path.lineTo(cx - s * 0.5f, cy);
                    path.lineTo(cx + s * 0.5f, cy + s * 0.62f);
                    canvas.drawPath(path, label);
                    canvas.drawLine(cx - s * 0.5f, cy, cx + s * 0.5f, cy, label);
                    break;
                default:
                    break;
            }
            label.setStrokeCap(Paint.Cap.BUTT);
            label.setStrokeJoin(Paint.Join.MITER);
            label.setStyle(Paint.Style.STROKE);
        }

        /**
         * 正文排版。打字机期间每帧可见字数都在变，但玩家停下来阅读时 reveal
         * 连续几百帧不变——那时重建 StaticLayout 纯属给低端 SoC 制造 GC 压力。
         */
        private void ensureLayout(int width, float size, float lineHeight) {
            int shown = offsetForGraphemes(reveal);
            if (layout != null && shown == layoutReveal && width == layoutWidth
                    && size == layoutSize && content.equals(layoutText)) {
                return;
            }
            SpannableString span = new SpannableString(content);
            span.setSpan(new ForegroundColorSpan(cInk), 0, shown, SpannableString.SPAN_EXCLUSIVE_EXCLUSIVE);
            span.setSpan(new ForegroundColorSpan(cUnread), shown, content.length(), SpannableString.SPAN_EXCLUSIVE_EXCLUSIVE);
            ink.setTextSize(size);
            ink.setColor(cInk);
            ink.setTypeface(Typeface.create("serif", Typeface.NORMAL));
            layout = StaticLayout.Builder
                    .obtain(span, 0, span.length(), ink, Math.max(1, width))
                    .setLineSpacing(0f, lineHeight / size)
                    .setAlignment(Layout.Alignment.ALIGN_NORMAL)
                    .setIncludePad(false)
                    .build();
            layoutReveal = shown;
            layoutWidth = width;
            layoutSize = size;
            layoutText = content;
        }

        /**
         * 把 grapheme 计数换成 UTF-16 偏移。
         *
         * Rust 的 {@code reveal} 是 grapheme 数（`text.graphemes(true).take(n)`）。
         * 直接当 code point 用会在含组合字符的日文上超前露字——半角假名的浊点、
         * 变体选择符都会让 1 grapheme 占 2 个 code point。切在组合字符中间时
         * SpannableString 还会把「か゛」画成一个孤立的重音符号。
         */
        private int offsetForGraphemes(int count) {
            if (count <= 0 || content.isEmpty()) return 0;
            java.text.BreakIterator boundary = java.text.BreakIterator.getCharacterInstance();
            boundary.setText(content);
            int offset = boundary.first();
            for (int i = 0; i < count; i++) {
                int next = boundary.next();
                if (next == java.text.BreakIterator.DONE) return content.length();
                offset = next;
            }
            return offset;
        }

        /** 冻结态的小标签：告诉玩家「上屏在开面板，这边先停着」。 */
        private void drawFrozenTag(Canvas canvas, int width, int height, float u) {
            String text = "上屏打开了面板";
            accent.setTextSize(16f * u);
            accent.setColor(cMuted);
            accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
            float w = accent.measureText(text);
            float padX = 16f * u;
            float h = 30f * u;
            RectF pill = new RectF(width * 0.5f - w * 0.5f - padX, height * 0.5f - h * 0.5f,
                width * 0.5f + w * 0.5f + padX, height * 0.5f + h * 0.5f);
            fill.setColor((cSheet & 0x00FFFFFF) | 0xF2000000);
            canvas.drawRect(pill, fill);
            stroke.setColor(cSheetEdge);
            stroke.setStrokeWidth(Math.max(1f, u / 2f));
            stroke.setStyle(Paint.Style.STROKE);
            canvas.drawRect(pill, stroke);
            canvas.drawText(text, width * 0.5f - w * 0.5f,
                pill.centerY() - (accent.ascent() + accent.descent()) * 0.5f, accent);
        }

        /**
         * 历史浮层。读 Rust 推来的 16 条，最新在最前；{@code historyScroll} 是像素偏移。
         *
         * <p>不复用上屏的 {@code View::History}：那页会盖住演出，而双屏的意义正是
         * 「上面继续演，下面往回翻」。代价是这里只能看、不能跳。
         */
        private void drawHistory(Canvas canvas, int width, int height, float u) {
            float left = PAGE_SIDE * u + PAGE_PAD_X * u * 0.5f;
            float right = width - PAGE_SIDE * u - PAGE_PAD_X * u * 0.5f;

            accent.setTextSize(16f * u);
            accent.setColor(cAccent);
            accent.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            canvas.drawText("对话记录", left, META_H * u * 0.62f, accent);

            String back = "返回阅读";
            accent.setTextSize(13f * u);
            accent.setColor(cMuted);
            accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
            float backWidth = accent.measureText(back) + 24f * u;
            float backHeight = 32f * u;
            float backX = right - backWidth;
            float backY = META_H * u * 0.5f - backHeight * 0.5f;
            historyBack.set(backX, backY, backX + backWidth, backY + backHeight);
            stroke.setColor(cLine);
            stroke.setStrokeWidth(Math.max(1f, u / 2f));
            stroke.setStyle(Paint.Style.STROKE);
            canvas.drawRoundRect(historyBack, backHeight * 0.5f, backHeight * 0.5f, stroke);
            canvas.drawText(back, backX + 12f * u,
                historyBack.centerY() - (accent.ascent() + accent.descent()) * 0.5f, accent);

            label.setColor(cLine);
            label.setStrokeWidth(Math.max(1f, u / 2f));
            canvas.drawLine(left, META_H * u, right, META_H * u, label);

            float listTop = META_H * u + 14f * u;
            float listBottom = height - PAGE_BOTTOM * u;
            buildHistoryLayouts((int) (right - left), u);

            float total = 0f;
            for (float itemHeight : historyHeights) total += itemHeight;
            historyMaxScroll = Math.max(0f, total - (listBottom - listTop));
            if (historyScroll > historyMaxScroll) historyScroll = historyMaxScroll;
            if (historyScroll < 0) historyScroll = 0f;

            if (historyLayouts.isEmpty()) {
                accent.setTextSize(18f * u);
                accent.setColor(cMuted);
                accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
                canvas.drawText("还没有可以回看的对话", left, listTop + 44f * u, accent);
                return;
            }

            canvas.save();
            canvas.clipRect(left, listTop, right, listBottom);
            float y = listTop - historyScroll;
            for (int i = 0; i < historyLayouts.size(); i++) {
                if (y > listBottom) break;
                String who = historyRows.get(i)[0];
                if (!who.isEmpty()) {
                    accent.setTextSize(14f * u);
                    accent.setColor(cAccent);
                    accent.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
                    canvas.drawText(who, left, y + 15f * u, accent);
                }
                canvas.save();
                canvas.translate(left, y + (who.isEmpty() ? 0f : 21f * u));
                historyLayouts.get(i).draw(canvas);
                canvas.restore();
                y += historyHeights.get(i);
            }
            canvas.restore();
        }

        /**
         * 历史条目排版缓存。16 条每帧重建 StaticLayout，在低端 SoC 上
         * 光 GC 就能把 20 Hz 的推送拖成 10 Hz，所以按宽度/字号/条数缓存。
         */
        private void buildHistoryLayouts(int width, float u) {
            float size = 19f * u;
            if (!historyDirty && width == historyWidth && size == historySize
                && historyLayouts.size() == historyRows.size()) {
                return;
            }
            historyLayouts.clear();
            historyHeights.clear();
            quiet.setTextSize(size);
            quiet.setColor(cInk);
            quiet.setTypeface(Typeface.create("serif", Typeface.NORMAL));
            for (String[] row : historyRows) {
                String text = row[1];
                StaticLayout layout = StaticLayout.Builder
                    .obtain(text, 0, text.length(), quiet, Math.max(1, width))
                    .setLineSpacing(0f, 1.55f)
                    .setIncludePad(false)
                    .setMaxLines(2)
                    .setEllipsize(TextUtils.TruncateAt.END)
                    .build();
                historyLayouts.add(layout);
                float height = layout.getHeight() + (row[0].isEmpty() ? 0f : 21f * u) + 16f * u;
                historyHeights.add(height);
            }
            historyWidth = width;
            historySize = size;
            historyDirty = false;
        }

        private void drawNotice(Canvas canvas, int width, int height, float u) {
            accent.setTextSize(24f * u);
            accent.setColor(cAccent);
            accent.setTypeface(Typeface.create("sans-serif", Typeface.NORMAL));
            float w = accent.measureText(notice);
            canvas.drawText(notice, width * 0.5f - w * 0.5f, height * 0.5f, accent);
        }

        /**
         * 历史浮层的键盘滚动。一步 42u（真机 84px，约半条），长按由事件重复驱动。
         */
        void nudge(String steps) {
            if (!historyOpen) return;
            float step;
            try {
                step = Float.parseFloat(steps) * 42f * unit();
            } catch (NumberFormatException ignored) {
                return;
            }
            historyScroll += step;
            if (historyScroll < 0) historyScroll = 0f;
            if (historyScroll > historyMaxScroll) historyScroll = historyMaxScroll;
            invalidate();
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            if(accessible&&owner.view==this)return accessibleTouch(event);
            if (owner.view != this || owner.state < READING || !validPanel) return false;
            int action = event.getActionMasked();
            if (action != MotionEvent.ACTION_UP && action != MotionEvent.ACTION_DOWN
                    && action != MotionEvent.ACTION_CANCEL && action != MotionEvent.ACTION_MOVE) {
                return true;
            }
            float x = event.getX();
            float y = event.getY();
            if (historyOpen) {
                if (action == MotionEvent.ACTION_DOWN) {
                    touchDownY = y;
                    touchLastY = y;
                    dragging = false;
                    return true;
                }
                if (action == MotionEvent.ACTION_MOVE) {
                    if (Math.abs(y - touchDownY) > 7f * unit()) dragging = true;
                    if (dragging) {
                        historyScroll -= (y - touchLastY);
                        if (historyScroll < 0) historyScroll = 0f;
                        if (historyScroll > historyMaxScroll) historyScroll = historyMaxScroll;
                        invalidate();
                    }
                    touchLastY = y;
                    return true;
                }
                if (action == MotionEvent.ACTION_CANCEL) {
                    dragging = false;
                    return true;
                }
                if (dragging) {
                    dragging = false;
                    return true;
                }
                if (historyBack.contains(x, y)) {
                    historyOpen = false;
                    // 上屏记着这个状态（实体 B 要先收浮层再退面板），得回声一次。
                    activity.subscreenTap("history:close");
                    invalidate();
                }
                return true;
            }
            // 面板态（frozen）也要能点「返回」和右上角主题按钮，所以只挡
            // 「既不在阅读、又没有可回放内容」的情况。
            if (!"story".equals(mode) && !"choice".equals(mode) && !frozen) return true;

            if (action == MotionEvent.ACTION_MOVE) {
                // 只有真的能滚才把位移当滚动：短句的纸上拖手指，
                // 不该有任何反应，更不该把这次点击吃掉。
                if (!dragging && maxScroll > 0 && Math.abs(y - touchDownY) > 7f * unit()) {
                    dragging = true;
                }
                if (dragging) {
                    scroll -= (y - touchLastY);
                    if (scroll < 0) scroll = 0f;
                    if (scroll > maxScroll) scroll = maxScroll;
                    invalidate();
                }
                touchLastY = y;
                return true;
            }

            if (action == MotionEvent.ACTION_CANCEL) {
                pressIndex = -1;
                pressBar = -1;
                pressReplay = false;
                pressTheme = false;
                invalidate();
                return true;
            }

            if (action == MotionEvent.ACTION_DOWN) {
                touchDownY = y;
                touchLastY = y;
                dragging = false;
                pressBar = barAt(x, y);
                if (cleanReading && !frozen && y >= getHeight() - BAR_H * unit()) {
                    long now = SystemClock.uptimeMillis();
                    if (now >= barUntil || pressBar < 0) {
                        // 只唤出底栏，抬手时不能点到刚出现的按钮。
                        pressBar = -1;
                        barStart = now;
                    }
                    barUntil = now + 3000;
                    postInvalidateDelayed(3000);
                }
                pressReplay = !replay.isEmpty() && replay.contains(x, y);
                pressTheme = themeDot.contains(x, y);
                pressIndex = -1;
                for (int i = 0; i < options.size(); i++) {
                    if (options.get(i).contains(x, y)) {
                        pressIndex = i;
                        break;
                    }
                }
                invalidate();
                return true;
            }

            // 抬起：按下与抬起必须落在同一块，滑走就作废，避免误触。
            int barPressed = pressBar;
            int index = pressIndex;
            boolean replayPressed = pressReplay;
            boolean themePressed = pressTheme;
            pressBar = -1;
            pressIndex = -1;
            pressReplay = false;
            pressTheme = false;
            invalidate();

            if (dragging) {
                // 这次抬手属于滚动，不是点击。
                dragging = false;
                return true;
            }
            if (themePressed && themeDot.contains(x, y)) {
                String next = nextTheme();
                themeToast = "配色 · " + themeName(next);
                themeToastAt = SystemClock.uptimeMillis();
                activity.subscreenTap("theme:" + next);
                postInvalidateDelayed(1600);
                return true;
            }
            if (barPressed >= 0 && barPressed == barAt(x, y) && barPressed < barCommands.length) {
                if ("history".equals(barCommands[barPressed])) {
                    // 历史留在下屏：上屏继续演，玩家在下面翻。
                    // 实体 SELECT 键走的是同一条路（上屏发 `history:open` 下来）。
                    historyOpen = true;
                    historyScroll = 0f;
                    activity.subscreenTap("history:open");
                    invalidate();
                    return true;
                }
                activity.subscreenTap(barCommands[barPressed]);
                return true;
            }
            if (replayPressed && !replay.isEmpty() && replay.contains(x, y)) {
                activity.subscreenTap("replay");
                return true;
            }
            if (index >= 0) {
                // 先点选中、再点确认：掌机上一次误触就换分支的代价太大了。
                if (index == armed) {
                    armed = -1;
                    activity.subscreenTap("choice:" + index);
                } else {
                    armed = index;
                }
                invalidate();
                return true;
            }
            if (!frozen && bodyBox.contains(x, y)) {
                // 选项界面里点正文不推进——那会把玩家的选择吞掉。
                if (choices.isEmpty()) {
                    if (cleanReading && skipping) activity.subscreenTap("skip");
                    else if (cleanReading && automatic) activity.subscreenTap("auto");
                    else activity.subscreenTap("advance");
                }
                return true;
            }
            return true;
        }

        private int barAt(float x, float y) {
            for (int i = 0; i < barCount && i < bar.length; i++) {
                if (bar[i] != null && bar[i].contains(x, y)) return i;
            }
            return -1;
        }

        private static String themeName(String key) {
            if ("classic".equals(key)) return "固定雾蓝";
            if ("night".equals(key)) return "夜间";
            return "色相染纸";
        }

        /** 主题循环：自动 → 雾蓝 → 夜间 → 自动。 */
        private String nextTheme() {
            if ("auto".equals(theme)) return "classic";
            if ("classic".equals(theme)) return "night";
            return "auto";
        }
    }
}
