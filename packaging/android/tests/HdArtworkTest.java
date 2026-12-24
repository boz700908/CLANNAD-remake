package org.springhill.clannadremake;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Host checks for ZIP layout, path validation and supplementing split packs. */
public final class HdArtworkTest {
    private static void checkFormats() throws IOException {
        for (int scale : new int[] {2, 4}) {
            int other = scale == 2 ? 4 : 2;
            String prefix = "art-upscaled/" + scale + "x/";
            String id = "clannad-art-animesharp-" + scale + "x";
            HdArtwork.PackFormat format = HdArtwork.PackFormat.detect(
                name -> name.equals(prefix + "manifest.json") ? 10 : -1);
            if (!format.prefix.equals(prefix) || !format.matches(1, scale, id)
                    || format.matches(2, scale, id) || format.matches(1, other, id)
                    || format.matches(1, scale, "clannad-art-animesharp-" + other + "x")) {
                throw new AssertionError("Wrong format validation for " + prefix);
            }
        }
        for (long size : new long[] {-1, 10}) {
            try {
                HdArtwork.PackFormat.detect(name -> size);
                throw new AssertionError("Expected exactly one supported manifest per ZIP");
            } catch (IOException expected) { }
        }
    }

    public static void main(String[] args) throws Exception {
        checkFormats();
        if (GameActivity.class.getMethod("hdAssetZip", long.class, String.class).getReturnType() != long.class) {
            throw new AssertionError("HD renderer expects a native ZIP handle");
        }
        String split = "clannad-remake-art-2x-20261214-01-of-03.zip";
        if (!"20261214".equals(HdArtwork.releaseHint(split, 2))
                || HdArtwork.releaseHint(split, 4) != null
                || HdArtwork.releaseHint(split.replace("-01-", "-04-"), 2) != null
                || HdArtwork.releaseHint("my.zip", 2) != null) {
            throw new AssertionError("Wrong ZIP release hint");
        }
        long mb = 1L << 20;
        if (HdArtwork.budgetMiB(8192*mb, 4096*mb, 512*mb, false, false) != 448
                || HdArtwork.budgetMiB(4096*mb, 1024*mb, 640*mb, false, false) != 128
                || HdArtwork.budgetMiB(2048*mb, 1024*mb, 128*mb, true, false) != 64
                || HdArtwork.budgetMiB(4096*mb, 300*mb, 256*mb, false, false) != 0
                || HdArtwork.budgetMiB(4096*mb, 1024*mb, 256*mb, false, true) != 0
                || HdArtwork.budgetMiB(4096*mb, 200*mb, 256*mb, false, false) != 0) {
            throw new AssertionError("Unexpected HD decode budget");
        }
        for (String path : new String[] { "CGAK.webp", "april19-21/CGYS10.webp", "日本語/立绘.webp" }) {
            if (!HdArtwork.validPath(path)) throw new AssertionError(path);
        }
        for (String path : new String[] { "", "../a.webp", "/a.webp", "a//b.webp", "a/./b.webp", "a\\b.webp", "a.png", "a\0.webp" }) {
            if (HdArtwork.validPath(path)) throw new AssertionError(path);
        }
        List<String> old = Arrays.asList("content://part-1", "content://part-2");
        List<String> selected = Arrays.asList("content://part-2", "content://part-3");
        if (!HdArtwork.mergeUris(old, selected, true).equals(
            Arrays.asList("content://part-1", "content://part-2", "content://part-3"))) {
            throw new AssertionError("Supplement must preserve and deduplicate existing parts");
        }
        if (!HdArtwork.mergeUris(old, selected, false).equals(selected)) {
            throw new AssertionError("Replacement must drop old parts");
        }
        List<String> maximum = new ArrayList<>();
        for (int i = 0; i < 64; i++) maximum.add("content://" + i);
        if (HdArtwork.mergeUris(maximum, maximum, true).size() != 64) throw new AssertionError("Deduplication");
        try {
            HdArtwork.mergeUris(maximum, selected, true);
            throw new AssertionError("Combined selection must respect the limit");
        } catch (IOException expected) { }
        System.out.println("Android HD format, path and supplement checks passed.");
    }
}
