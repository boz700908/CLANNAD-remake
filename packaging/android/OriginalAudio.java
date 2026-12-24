package org.springhill.clannadremake;

import android.app.Activity;
import android.app.Dialog;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.widget.*;
import java.io.IOException;
import java.util.Locale;
import org.json.JSONArray;
import org.json.JSONObject;

/** Only the user-selected document tree is traversed; media stays with its provider. */
final class OriginalAudio {
    static final int REQUEST = 2172;
    static final int ART_REQUEST = 2173;
    private final GameActivity activity;
    private Dialog dialog;
    private OriginalAudioCard card;
    private LinearLayout page, footer;
    private TextView header, status;
    private String step = "", problem = "";
    private Uri candidate;
    private boolean accelerate, choosing;
    private static final int INK = 0xff264c3d, GREEN = 0xff28644f;
    OriginalAudio(GameActivity activity) {
        this.activity = activity;
    }

    String list(String location, boolean artwork) throws Exception {
        return list(location, artwork, false);
    }
    String listSaves(String location) throws Exception {
        return list(location, false, true);
    }
    private String list(String location, boolean artwork, boolean saves) throws Exception {
        Uri uri = Uri.parse(location);
        String id = DocumentsContract.isDocumentUri(activity, uri)
            ? DocumentsContract.getDocumentId(uri)
            : DocumentsContract.getTreeDocumentId(uri);
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(uri, id);
        JSONArray result = new JSONArray();
        try (Cursor cursor = queryChildren(children, !artwork && !saves)) {
            if (cursor == null)
                throw new IOException("目录不可访问");
            int size = cursor.getColumnIndex(Document.COLUMN_SIZE);
            int modified = cursor.getColumnIndex(Document.COLUMN_LAST_MODIFIED);
            int count = 0;
            while (cursor.moveToNext()) {
                if (++count > 100000)
                    throw new IOException("请选择具体的游戏目录");
                String name = cursor.getString(1);
                if (name == null || name.equals(".git"))
                    continue;
                boolean folder = Document.MIME_TYPE_DIR.equals(cursor.getString(2));
                String lower = name.toLowerCase(Locale.ROOT);
                boolean matches = saves ? lower.endsWith(".sav")
                        || lower.equals("siglusengine_steam.exe") || lower.equals("mode.cgm") || lower.equals("scenezh.pck")
                    : artwork ? lower.endsWith(".g00")
                    : lower.endsWith(".nwa") || lower.endsWith(".ovk")
                        || lower.endsWith(".wmv") || lower.endsWith(".omv") || lower.endsWith(".dbs")
                        || (lower.endsWith(".g00") && (lower.startsWith("ktc")
                            || lower.startsWith("sr_name") || lower.startsWith("sr_als")
                            || lower.startsWith("stt_lb") || lower.equals("spsckey10.g00")));
                if (!folder && !matches)
                    continue;
                Uri child = DocumentsContract.buildDocumentUriUsingTree(uri, cursor.getString(0));
                JSONArray row = new JSONArray().put(name).put(child.toString()).put(folder);
                if (!saves) {
                    // Providers may omit metadata. Fall back to descriptor checks in that case.
                    row.put(size < 0 || cursor.isNull(size) ? JSONObject.NULL : cursor.getLong(size));
                    row.put(modified < 0 || cursor.isNull(modified) ? JSONObject.NULL : cursor.getLong(modified));
                }
                result.put(row);
            }
        }
        return result.toString();
    }
    private Cursor queryChildren(Uri children, boolean metadata) {
        String[] basic = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE};
        if (metadata) {
            String[] columns = {basic[0], basic[1], basic[2],
                Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED};
            try {
                return activity.getContentResolver().query(children, columns, null, null, null);
            } catch (IllegalArgumentException | UnsupportedOperationException ignored) {
                // Some providers reject optional columns. Permission failures must propagate.
            }
        }
        return activity.getContentResolver().query(children, basic, null, null, null);
    }
    int open(String uri) throws IOException {
        try (ParcelFileDescriptor fd =
                 activity.getContentResolver().openFileDescriptor(Uri.parse(uri), "r")) {
            if (fd == null)
                throw new IOException("原版文件不可访问");
            return fd.detachFd();
        }
    }

    private int dp(int n) {
        return Math.round(n * activity.getResources().getDisplayMetrics().density);
    }
    private TextView text(String s, int size) {
        TextView v = new TextView(activity);
        v.setText(s);
        v.setTextSize(size);
        v.setTextColor(INK);
        v.setIncludeFontPadding(false);
        v.setLineSpacing(0, 1.15f);
        v.setPadding(0, dp(4), 0, dp(4));
        return v;
    }
    private void body(String s) {
        page.addView(text(s, 15));
    }
    private void button(LinearLayout parent, String s, boolean primary, Runnable action) {
        Button b = new Button(activity);
        b.setAllCaps(false);
        b.setText(s);
        b.setTextSize(14);
        b.setTextColor(primary ? Color.WHITE : GREEN);
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(dp(48));
        b.setMinimumHeight(dp(48));
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(primary ? GREEN : Color.TRANSPARENT);
        shape.setCornerRadius(dp(4));
        b.setBackground(shape);
        b.setPadding(dp(12), 0, dp(12), 0);
        b.setOnClickListener(v -> action.run());
        if (parent == footer && primary && footer.getChildCount() > 0) {
            footer.addView(new View(activity), new LinearLayout.LayoutParams(0, 1, 1));
        }
        if (parent == page)
            b.setGravity(Gravity.LEFT | Gravity.CENTER_VERTICAL);
        parent.addView(b);
    }
    private void create() {
        if (dialog != null)
            return;
        dialog = new Dialog(activity);
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dialog.setCanceledOnTouchOutside(false);
        dialog.setOnCancelListener(d -> activity.finish());
        dialog.setOnKeyListener((d, key, event) -> {
            if (key != android.view.KeyEvent.KEYCODE_BACK)
                return false;
            if (event.getAction() == android.view.KeyEvent.ACTION_UP) {
                switch (step) {
                    case "transfer":
                        show("welcome");
                        break;
                    case "select":
                        show("transfer");
                        break;
                    case "error":
                    case "denied":
                        show("select");
                        break;
                    default:
                        activity.finish();
                }
            }
            return true;
        });
        card = new OriginalAudioCard(activity);
        page = card.page;
        footer = card.actions;
        header = card.heading;
        dialog.setContentView(card);
        Window w = dialog.getWindow();
        w.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        w.setDimAmount(.12f);
        w.addFlags(android.view.WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        w.getDecorView().setSystemUiVisibility(
            activity.getWindow().getDecorView().getSystemUiVisibility());
        dialog.show();
        resize();
    }
    void resize() {
        if (dialog == null || !dialog.isShowing())
            return;
        View root = activity.getWindow().getDecorView();
        int left = 0, top = 0, rightInset = 0, bottom = 0;
        android.view.WindowInsets insets = root.getRootWindowInsets();
        if (insets != null) {
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets safe =
                    insets.getInsets(android.view.WindowInsets.Type.systemBars()
                        | android.view.WindowInsets.Type.displayCutout());
                left = safe.left;
                top = safe.top;
                rightInset = safe.right;
                bottom = safe.bottom;
            } else {
                left = insets.getSystemWindowInsetLeft();
                top = insets.getSystemWindowInsetTop();
                rightInset = insets.getSystemWindowInsetRight();
                bottom = insets.getSystemWindowInsetBottom();
                if (android.os.Build.VERSION.SDK_INT >= 28 && insets.getDisplayCutout() != null) {
                    android.view.DisplayCutout cutout = insets.getDisplayCutout();
                    left = Math.max(left, cutout.getSafeInsetLeft());
                    top = Math.max(top, cutout.getSafeInsetTop());
                    rightInset = Math.max(rightInset, cutout.getSafeInsetRight());
                    bottom = Math.max(bottom, cutout.getSafeInsetBottom());
                }
            }
        }
        int width = root.getWidth() - left - rightInset, height = root.getHeight() - top - bottom;
        if (width <= 0 || height <= 0)
            return;
        boolean phone = Math.min(width, height) < dp(600);
        int margin = dp(phone ? 4 : 12);
        int w = Math.max(1, width - margin * 2), h = Math.max(1, height - margin * 2);
        if (height >= dp(420))
            w = Math.min(w, dp(668));
        card.setViewport(width, height, w, h);
        Window window = dialog.getWindow();
        android.view.WindowManager.LayoutParams attr = window.getAttributes();
        if (attr.width != w || attr.height != android.view.ViewGroup.LayoutParams.WRAP_CONTENT || attr.x != (left - rightInset) / 2
            || attr.y != (top - bottom) / 2) {
            attr.width = w;
            attr.height = android.view.ViewGroup.LayoutParams.WRAP_CONTENT;
            attr.gravity = Gravity.CENTER;
            attr.x = (left - rightInset) / 2;
            attr.y = (top - bottom) / 2;
            window.setAttributes(attr);
        }
    }
    void status(String state, String detail) {
        activity.runOnUiThread(() -> {
            if (activity.isFinishing() || activity.isDestroyed())
                return;
            if (state.equals("done")) {
                if (candidate != null) {
                    commitGrant(candidate);
                    candidate = null;
                }
                close();
                step = "";
                return;
            }
            if (state.equals("checking") && step.equals("checking") && status != null) {
                if (!android.text.TextUtils.equals(status.getText(), detail)) status.setText(detail);
                return;
            }
            problem = detail;
            show(state);
        });
    }
    private void show(String next) {
        if (activity.isFinishing() || activity.isDestroyed())
            return;
        create();
        step = next;
        status = null;
        page.removeAllViews();
        footer.removeAllViews();
        card.scroll.scrollTo(0, 0);
        switch (next) {
            case "welcome":
                header.setText("先准备好原版游戏资源");
                body("手机版需要读取你自己的《CLANNAD》官方资源。remake 要依赖原版游戏才能启动。");
                body("在电脑上找到原版游戏的安装目录，下一步将整个文件夹复制到手机。");
                TextView help =
                    text("Steam「库」→ 右键《CLANNAD》→「管理」→「浏览本地文件」。", 14);
                button(page, "如何在 Steam 中找到原版？", false,
                    ()
                        -> help.setVisibility(
                            help.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE));
                page.addView(help);
                help.setVisibility(View.GONE);
                button(footer, "下一步", true, () -> show("transfer"));
                break;
            case "transfer":
                header.setText("把原版游戏复制到手机");
                body("把电脑上的整个原版游戏文件夹复制到手机上，放在你自己容易找到的位置。");
                button(footer, "上一步", false, () -> show("welcome"));
                button(footer, "下一步", true, () -> show("select"));
                break;
            case "select":
                header.setText("选择手机上的原版目录");
                body("点击「选择文件夹」，选中手机上的原版游戏目录。");
                body("如果系统询问是否允许访问，请点「允许」，让 remake 读取其中的游戏资源。");
                CheckBox toggle = new CheckBox(activity);
                toggle.setText("游戏资源加速");
                toggle.setTextColor(INK);
                toggle.setChecked(accelerate);
                toggle.setOnCheckedChangeListener((b, v) -> accelerate = v);
                page.addView(toggle);
                page.addView(text("默认直接读取所选目录。勾选后，进入游戏时会在后台将 remake "
                    + "必要的资源复制到应用目录，额外占用手机存储空间。不勾选也能正常游戏。", 13));
                button(footer, "上一步", false, () -> show("transfer"));
                button(footer, "选择文件夹", true, this::choose);
                break;
            case "checking":
                header.setText("正在核验原版资源");
                status = text(problem, 15);
                status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
                page.addView(status);
                break;
            case "error":
                header.setText("请检查原版资源");
                body(problem);
                body("请确认选中完整的原版游戏文件夹。如果传输中断，请从电脑重新复制整个目录，再核验。");
                button(footer, "传输步骤", false, () -> show("transfer"));
                button(footer, "重选目录", candidate == null, this::choose);
                if (candidate != null)
                    button(footer, "重新核验", true, this::verify);
                break;
            default:
                header.setText("尚未获得目录读取权限");
                body("请打开你传到手机的原版游戏文件夹，并点「使用此文件夹」和「允许」。");
                button(footer, "传输步骤", false, () -> show("transfer"));
                button(footer, "重新选择", true, this::choose);
        }
    }
    String artDirectory(String candidate) {
        return prefs().getString("art", candidate.isEmpty() ? prefs().getString("active", "") : candidate);
    }
    void chooseArt() {
        activity.runOnUiThread(() -> {
            try {
                openTree(ART_REQUEST);
            } catch (RuntimeException error) {
                GameActivity.originalArtPicked("", "无法打开系统文件选择器");
            }
        });
    }
    void artResult(int result, Intent data) {
        Uri uri = result == Activity.RESULT_OK && data != null ? data.getData() : null;
        GameActivity.originalArtPicked(uri == null ? "" : uri.toString(), "");
    }
    void rememberArt(String location) {
        Uri uri = Uri.parse(location);
        activity.getContentResolver().takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        android.content.SharedPreferences p = prefs();
        String old = p.getString("art", null);
        p.edit().putString("art", location).apply();
        if (old != null && !old.equals(p.getString("pending", null)))
            releaseUnless(old, location, p.getString("active", null));
    }
    private void openTree(int request) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
        activity.startActivityForResult(intent, request);
    }
    private void choose() {
        if (choosing)
            return;
        try {
            openTree(REQUEST);
            choosing = true;
        } catch (android.content.ActivityNotFoundException err) {
            problem = "此设备没有可用的系统文件管理器。请启用「文件」后重试。";
            show("error");
        }
    }
    void result(int result, Intent data) {
        choosing = false;
        if (result != Activity.RESULT_OK || data == null || data.getData() == null) {
            show("denied");
            return;
        }
        Uri selected = data.getData();
        try {
            activity.getContentResolver().takePersistableUriPermission(
                selected, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } catch (SecurityException e) {
            show("denied");
            return;
        }
        android.content.SharedPreferences prefs = prefs();
        releaseUnless(
            prefs.getString("pending", null), selected.toString(), prefs.getString("active", null));
        prefs.edit().putString("pending", selected.toString()).apply();
        candidate = selected;
        verify();
    }
    private void verify() {
        problem = "正在读取所选目录…";
        show("checking");
        GameActivity.selectOriginalDirectory(candidate.toString(), accelerate);
    }
    private android.content.SharedPreferences prefs() {
        return activity.getSharedPreferences("original_audio_grants", 0);
    }
    private void releaseUnless(String old, String selected, String keep) {
        if (old != null && !old.equals(selected) && !old.equals(keep) && !old.equals(prefs().getString("art", null))) {
            try {
                activity.getContentResolver().releasePersistableUriPermission(
                    Uri.parse(old), Intent.FLAG_GRANT_READ_URI_PERMISSION);
            } catch (SecurityException ignored) {
            }
        }
    }
    private void commitGrant(Uri selected) {
        android.content.SharedPreferences p = prefs();
        releaseUnless(p.getString("active", null), selected.toString(), null);
        p.edit().putString("active", selected.toString()).remove("pending").apply();
    }
    void close() {
        if (dialog != null) {
            dialog.dismiss();
            dialog = null;
            card = null;
            page = footer = null;
            header = status = null;
        }
    }
}
