package org.springhill.clannadremake;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import org.json.JSONArray;
import org.json.JSONObject;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Retains SAF grants and seekable ZIP descriptors, never an extracted image tree. */
final class HdArtwork {
    static final int REQUEST = 4204;
    private static final int MANIFEST_LIMIT = 16 * 1024 * 1024;
    private static final int IMAGE_LIMIT = 64 * 1024 * 1024;

    // Leave room for the game, GPU textures, other apps and the system low-memory reserve.
    static int budgetMiB(long total, long available, long threshold, boolean lowRam, boolean pressure) {
        if (pressure || available <= threshold) return 0;
        long mib = Math.min(total / (lowRam ? 32 : 12), (available - threshold) / 3) >> 20;
        return mib < 48 ? 0 : (int) Math.min(mib, 448);
    }

    interface EntrySize {
        long size(String name) throws IOException;
    }

    enum PackFormat {
        TWO(2), FOUR(4);

        final int scale;
        final String prefix;

        PackFormat(int scale) {
            this.scale = scale;
            this.prefix = "art-upscaled/" + scale + "x/";
        }

        static PackFormat detect(EntrySize zip) throws IOException {
            PackFormat found = null;
            for (PackFormat format : values()) {
                if (zip.size(format.prefix + "manifest.json") < 0) continue;
                if (found != null) throw new IOException("一个 ZIP 内只能包含一种高清倍率");
                found = format;
            }
            if (found == null) throw new IOException("未找到 2× 或 4× 高清包清单");
            return found;
        }

        boolean matches(int version, int declaredScale, String packId) {
            return version == 1 && declaredScale == scale
                && ("clannad-art-animesharp-" + scale + "x").equals(packId);
        }
    }

    private final GameActivity activity;
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Object lock = new Object();
    private ArchiveSet mounted;
    private long generation;
    private boolean closed;
    private boolean supplement;

    HdArtwork(GameActivity activity) { this.activity = activity; }

    // Older ZIP manifests have no date. A provider's display name is only
    // useful as a version hint after the content and pack format match.
    static String releaseHint(String name, int scale) {
        if (name == null) return null;
        java.util.regex.Matcher parts = java.util.regex.Pattern.compile(
            "clannad-remake-art-" + scale + "x-([0-9]{8})-([0-9]{2,4})-of-([0-9]{2,4})\\.zip").matcher(name);
        if (!parts.matches()) return null;
        int index = Integer.parseInt(parts.group(2)), total = Integer.parseInt(parts.group(3));
        if (index < 1 || index > total) return null;
        // The Rust reader also validates the calendar date.
        return parts.group(1);
    }

    private String releaseHint(Uri uri, int scale) {
        try (android.database.Cursor cursor = activity.getContentResolver().query(uri,
                new String[] {android.provider.OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) return releaseHint(cursor.getString(0), scale);
        } catch (RuntimeException unavailable) {
            // A display name is optional. Keep supporting providers without one.
        }
        return null;
    }

    private SharedPreferences preferences() {
        return activity.getSharedPreferences("hd-artwork", Activity.MODE_PRIVATE);
    }

    void choose(boolean supplement) {
        activity.runOnUiThread(() -> {
            try {
                this.supplement = supplement;
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {
                    "application/zip", "application/x-zip-compressed", "application/octet-stream" });
                intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
                activity.startActivityForResult(intent, REQUEST);
            } catch (RuntimeException error) {
                GameActivity.hdPackResult("无法打开系统文件选择器");
            }
        });
    }

    void restore() {
        worker.execute(() -> {
            try {
                List<String> uris = parseUris(preferences().getString("uris", "[]"));
                if (uris.isEmpty()) { GameActivity.hdPackResult(""); return; }
                mount(uris, false, new ArrayList<>());
            } catch (Exception error) {
                GameActivity.hdPackResult("上次的高清包无法访问，已使用标准素材；可重新导入");
            }
        });
    }

    void result(int resultCode, Intent data) {
        if (resultCode != Activity.RESULT_OK || data == null) {
            GameActivity.hdPackResult("已取消高清包导入");
            return;
        }
        LinkedHashSet<String> selected = new LinkedHashSet<>();
        ClipData clips = data.getClipData();
        if (clips != null) {
            for (int i = 0; i < clips.getItemCount(); i++) selected.add(clips.getItemAt(i).getUri().toString());
        } else if (data.getData() != null) selected.add(data.getData().toString());
        if (selected.isEmpty() || selected.size() > 64) {
            GameActivity.hdPackResult("请选择 1 至 64 个本地高清 ZIP 包");
            return;
        }
        final boolean append = supplement;
        worker.execute(() -> {
            List<String> granted = new ArrayList<>();
            String previous = preferences().getString("uris", "[]");
            try {
                List<String> oldUris = parseUris(previous);
                List<String> uris = mergeUris(oldUris, new ArrayList<>(selected), append);
                for (String value : selected) {
                    activity.getContentResolver().takePersistableUriPermission(
                        Uri.parse(value), Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    if (!oldUris.contains(value)) granted.add(value);
                }
                List<String> retained = mount(uris, true, new ArrayList<>(selected));
                for (String value : oldUris) {
                    if (!retained.contains(value)) release(value);
                }
            } catch (Exception error) {
                for (String value : granted) release(value);
                GameActivity.hdPackResult("高清包导入失败：" + error.getMessage());
            }
        });
    }

    private void release(String value) {
        try { activity.getContentResolver().releasePersistableUriPermission(
            Uri.parse(value), Intent.FLAG_GRANT_READ_URI_PERMISSION); }
        catch (RuntimeException ignored) { }
    }

    private static List<String> parseUris(String saved) throws Exception {
        JSONArray values = new JSONArray(saved);
        if (values.length() > 64) throw new IOException("高清包数量过多");
        List<String> result = new ArrayList<>();
        for (int i = 0; i < values.length(); i++) result.add(values.getString(i));
        return result;
    }

    static List<String> mergeUris(List<String> previous, List<String> selected, boolean append) throws IOException {
        LinkedHashSet<String> result = new LinkedHashSet<>();
        if (append) result.addAll(previous);
        result.addAll(selected);
        if (result.isEmpty() || result.size() > 64) throw new IOException("最多可同时使用 64 个高清 ZIP 包");
        return new ArrayList<>(result);
    }

    private List<String> mount(List<String> uris, boolean activate, List<String> required) throws Exception {
        ArchiveSet next = new ArchiveSet();
        ArchiveSet old = null;
        boolean adopted = false;
        String previous = preferences().getString("uris", "[]");
        try {
            byte[] manifestHash = null;
            JSONObject manifest = null;
            JSONObject available = new JSONObject();
            String versionHint = null;
            boolean conflictingHints = false;
            // Newly selected ZIPs define the version. Keep existing matching
            // parts, but allow a newer release to replace an outdated set.
            for (String value : mergeUris(required, uris, true)) {
                OpenZip source;
                try {
                    ParcelFileDescriptor descriptor = activity.getContentResolver().openFileDescriptor(Uri.parse(value), "r");
                    if (descriptor == null) throw new IOException("无法读取所选文件");
                    try { source = new OpenZip(descriptor, new NativeZip(descriptor.getFd())); }
                    catch (IOException error) { descriptor.close(); throw error; }
                } catch (IOException | SecurityException error) {
                    // An older SAF grant can expire; supplementing must still let
                    // the player restore the missing part by selecting another ZIP.
                    if (!required.contains(value)) continue;
                    throw new IOException("请选择已下载到本地的 ZIP 文件", error);
                }
                next.archives.add(source);
                PackFormat format = PackFormat.detect(source.zip::size);
                byte[] bytes = readEntry(source.zip, format.prefix + "manifest.json", MANIFEST_LIMIT);
                byte[] digest = MessageDigest.getInstance("SHA-256").digest(bytes);
                if (manifestHash != null && (next.format != format || !Arrays.equals(manifestHash, digest))) {
                    if (!required.contains(value)) {
                        next.archives.remove(source);
                        source.close();
                        continue;
                    }
                    throw new IOException("请选择同一倍率、同一版本的高清分包");
                }
                manifestHash = digest;
                if (manifest == null) {
                    manifest = new JSONObject(new String(bytes, StandardCharsets.UTF_8));
                    if (!format.matches(manifest.getInt("format_version"), manifest.getInt("scale"),
                            manifest.getString("pack_id"))) {
                        throw new IOException("高清包清单版本或倍率与目录不匹配");
                    }
                    next.format = format;
                }
                next.uris.add(value);
                if (!manifest.has("release_version")) {
                    String hint = releaseHint(Uri.parse(value), format.scale);
                    if (hint != null) {
                        if (versionHint != null && !versionHint.equals(hint)) conflictingHints = true;
                        versionHint = hint;
                    }
                }
                JSONObject entries = manifest.getJSONObject("results");
                Iterator<String> ids = entries.keys();
                while (ids.hasNext()) {
                    String id = ids.next();
                    JSONObject entry = entries.getJSONObject(id);
                    String path = entry.getString("path");
                    if (!validPath(path)) throw new IOException("高清包含有无效路径");
                    long member = source.zip.size(format.prefix + path);
                    if (member < 0) continue;
                    long length = entry.getLong("bytes");
                    if (length <= 0 || length > IMAGE_LIMIT || member != length) {
                        throw new IOException("高清图片长度异常");
                    }
                    next.files.put(path, source);
                    available.put(id, entry);
                }
            }
            if (manifest == null || next.files.isEmpty()) throw new IOException("包内没有可用高清图片");
            manifest.put("results", available);
            if (!conflictingHints && versionHint != null) manifest.put("release_version", versionHint);
            byte[] filtered = manifest.toString().getBytes(StandardCharsets.UTF_8);
            if (filtered.length > MANIFEST_LIMIT) throw new IOException("高清清单过大");
            synchronized (lock) {
                if (closed) throw new IOException("游戏正在退出");
                next.generation = ++generation;
                old = mounted;
                mounted = next;
                boolean saved = !activate || preferences().edit().putString("uris", new JSONArray(next.uris).toString()).commit();
                if (!saved || !GameActivity.mountHdPack(next.generation, filtered, activate)) {
                    mounted = old;
                    if (activate) preferences().edit().putString("uris", previous).commit();
                    throw new IOException("高清清单校验失败，当前素材未更改");
                }
                adopted = true;
            }
            return new ArrayList<>(next.uris);
        } finally {
            if (adopted) { if (old != null) old.close(); }
            else {
                synchronized (lock) { if (mounted == next) mounted = old; }
                next.close();
            }
        }
    }

    // Only the handle crosses JNI. Do not hold the mount lock during ZIP I/O.
    long assetZip(long expectedGeneration, String path) throws IOException {
        synchronized (lock) {
            if (mounted == null || mounted.generation != expectedGeneration) {
                throw new IOException("高清包已更换或不可用");
            }
            OpenZip source = mounted.files.get(path);
            if (source == null) throw new IOException("高清图片缺失");
            return source.zip.handle;
        }
    }

    static boolean validPath(String path) {
        if (path.isEmpty() || path.indexOf('\\') >= 0 || path.indexOf('\0') >= 0 || !path.endsWith(".webp")) return false;
        for (String part : path.split("/", -1)) {
            if (part.isEmpty() || part.equals(".") || part.equals("..")) return false;
        }
        return true;
    }

    static byte[] readEntry(NativeZip zip, String name, int limit) throws IOException {
        return GameActivity.readHdZip(zip.handle, name, limit);
    }

    void close() {
        worker.shutdownNow();
        synchronized (lock) {
            closed = true;
            if (mounted != null) mounted.close();
            mounted = null;
        }
    }

    private static final class OpenZip {
        final ParcelFileDescriptor descriptor;
        final NativeZip zip;
        OpenZip(ParcelFileDescriptor descriptor, NativeZip zip) { this.descriptor = descriptor; this.zip = zip; }
        void close() {
            zip.close();
            try { descriptor.close(); } catch (IOException ignored) { }
        }
    }

    private static final class NativeZip {
        final long handle;
        NativeZip(int descriptor) throws IOException { handle = GameActivity.openHdZip(descriptor); }
        long size(String name) throws IOException { return GameActivity.hdZipEntrySize(handle, name); }
        void close() { GameActivity.closeHdZip(handle); }
    }

    private static final class ArchiveSet {
        PackFormat format;
        long generation;
        final List<String> uris = new ArrayList<>();
        final List<OpenZip> archives = new ArrayList<>();
        final Map<String, OpenZip> files = new HashMap<>();
        void close() { for (OpenZip archive : archives) archive.close(); }
    }
}
