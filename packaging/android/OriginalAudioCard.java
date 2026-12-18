package org.springhill.clannadremake;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/** Measures the instructions at their actual width, reserving space for the buttons before scrolling. */
final class OriginalAudioCard extends ViewGroup {
    final TextView heading;
    final LinearLayout page, actions;
    final ScrollView scroll;
    private final LinearLayout reading, headingRow, actionBar;
    private final Bookmark bookmark;
    private int heightLimit = Integer.MAX_VALUE, gutter;
    private boolean narrow;

    OriginalAudioCard(Context context) {
        super(context);
        GradientDrawable paper = new GradientDrawable();
        paper.setColor(0xfffbfaf2);
        paper.setCornerRadius(dp(5));
        setBackground(paper);
        setClipToOutline(true);

        scroll = new ScrollView(context);
        addView(scroll);
        reading = column();
        scroll.addView(reading);
        headingRow = new LinearLayout(context);
        headingRow.setGravity(Gravity.CENTER_VERTICAL);
        reading.addView(headingRow);
        heading = new TextView(context);
        heading.setTextColor(0xff24463b);
        heading.setTypeface(Typeface.SERIF, Typeface.BOLD);
        heading.setIncludeFontPadding(false);
        if (android.os.Build.VERSION.SDK_INT >= 28) heading.setAccessibilityHeading(true);
        headingRow.addView(heading, new LinearLayout.LayoutParams(0, -2, 1));
        page = column();
        reading.addView(page);

        actionBar = column();
        actionBar.setBackgroundColor(0xfff4f6ed);
        View divider = new View(context);
        divider.setBackgroundColor(0xffccd9cb);
        actionBar.addView(divider, -1, dp(1));
        actions = new LinearLayout(context);
        actions.setGravity(Gravity.RIGHT | Gravity.CENTER_VERTICAL);
        actionBar.addView(actions);
        addView(actionBar);

        bookmark = new Bookmark(context);
        addView(bookmark);
    }

    private LinearLayout column() {
        LinearLayout view = new LinearLayout(getContext());
        view.setOrientation(LinearLayout.VERTICAL);
        return view;
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    void setViewport(int width, int height, int cardWidth, int availableHeight) {
        boolean portrait = width <= dp(520) && width <= height && height >= dp(420);
        gutter = Math.max(dp(16), Math.min(dp(28), Math.round(width * .03f)));
        heightLimit = availableHeight;
        heading.setTextSize(Math.max(23f, Math.min(32f,
            width / getResources().getDisplayMetrics().density * .025f)));
        if (narrow != portrait) {
            ((ViewGroup) bookmark.getParent()).removeView(bookmark);
            narrow = portrait;
            if (narrow)
                headingRow.addView(bookmark);
            else
                addView(bookmark);
        }
        if (narrow) {
            int artWidth = Math.max(dp(84), Math.min(dp(116), Math.round(cardWidth * .27f)));
            bookmark.setLayoutParams(new LinearLayout.LayoutParams(artWidth - gutter, dp(108)));
            headingRow.setPadding(gutter, 0, gutter, 0);
            heading.setPadding(0, dp(12), gutter, dp(12));
            reading.setPadding(0, 0, 0, 0);
            page.setPadding(gutter, dp(4), gutter, dp(14));
        } else {
            headingRow.setPadding(0, 0, 0, 0);
            heading.setPadding(0, 0, 0, dp(10));
            reading.setPadding(gutter, dp(20), gutter, dp(12));
            page.setPadding(0, 0, 0, 0);
        }
        actions.setPadding(gutter, dp(4), gutter, dp(4));
        requestLayout();
    }

    @Override protected void onMeasure(int widthSpec, int heightSpec) {
        int width = MeasureSpec.getSize(widthSpec);
        int maxHeight = MeasureSpec.getMode(heightSpec) == MeasureSpec.UNSPECIFIED ? heightLimit
            : Math.min(heightLimit, MeasureSpec.getSize(heightSpec));
        int artColumn = narrow ? 0 : Math.round(width * .23f);
        int textWidth = MeasureSpec.makeMeasureSpec(width - artColumn, MeasureSpec.EXACTLY);
        int available = MeasureSpec.makeMeasureSpec(maxHeight, MeasureSpec.AT_MOST);

        // Keep large accessibility text and the three recovery actions reachable.
        int buttonWidth = 2 * gutter;
        for (int i = 0; i < actions.getChildCount(); ++i) {
            View button = actions.getChildAt(i);
            if (button instanceof android.widget.Button) {
                button.measure(MeasureSpec.UNSPECIFIED, available);
                buttonWidth += button.getMeasuredWidth();
            }
        }
        actions.setOrientation(buttonWidth > width - artColumn ? LinearLayout.VERTICAL : LinearLayout.HORIZONTAL);
        int barHeight = 0;
        if (actions.getChildCount() > 0) {
            actionBar.measure(textWidth, available);
            barHeight = actionBar.getMeasuredHeight();
        }
        scroll.measure(textWidth, MeasureSpec.makeMeasureSpec(maxHeight - barHeight, MeasureSpec.AT_MOST));
        int height = scroll.getMeasuredHeight() + barHeight;
        if (!narrow) {
            bookmark.measure(MeasureSpec.makeMeasureSpec(Math.max(0, artColumn - dp(12)), MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(Math.max(0, height - dp(8)), MeasureSpec.EXACTLY));
        }
        setMeasuredDimension(width, height);
    }

    @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int w = scroll.getMeasuredWidth(), h = scroll.getMeasuredHeight();
        scroll.layout(0, 0, w, h);
        actionBar.layout(0, h, w, b - t);
        if (!narrow)
            bookmark.layout(w, 0, w + bookmark.getMeasuredWidth(), bookmark.getMeasuredHeight());
    }

    /** Draw the opening CG with the same focal point and paper notch as the preview. */
    private static final class Bookmark extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Path outline = new Path();
        private final RectF frame = new RectF();
        private final Rect imageBounds = new Rect();
        private Bitmap portrait;

        Bookmark(Context context) {
            super(context);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
            new Thread(() -> {
                byte[] data = GameActivity.openingPortrait();
                if (data == null) return;
                BitmapFactory.Options options = new BitmapFactory.Options();
                options.inSampleSize = getResources().getDisplayMetrics().density >= 2f ? 1 : 2;
                Bitmap bitmap = BitmapFactory.decodeByteArray(data, 0, data.length, options);
                if (bitmap != null) post(() -> {
                    portrait = bitmap;
                    imageBounds.set(0, 0, bitmap.getWidth(), bitmap.getHeight());
                    invalidate();
                });
            }, "original-audio-bookmark").start();
        }

        @Override protected void onSizeChanged(int w, int h, int oldW, int oldH) {
            float density = getResources().getDisplayMetrics().density;
            outline.reset();
            outline.moveTo(0, 0);
            outline.lineTo(w, 0);
            outline.lineTo(w, h);
            outline.lineTo(w / 2f, Math.max(0, h - 12 * density));
            outline.lineTo(0, h);
            outline.close();
            frame.set(5 * density, 0, w - 5 * density, h);
        }

        @Override protected void onDraw(Canvas canvas) {
            canvas.save();
            canvas.clipPath(outline);
            canvas.drawColor(0xffe5e8cf);
            if (portrait != null && !frame.isEmpty()) {
                canvas.clipRect(frame);
                float scale = Math.max(frame.width() / portrait.getWidth(), frame.height() / portrait.getHeight());
                float focus = getWidth() <= getHeight() * .4f ? .60f : .64f;
                canvas.translate(frame.left + (frame.width() - portrait.getWidth() * scale) * focus,
                    (frame.height() - portrait.getHeight() * scale) * .43f);
                canvas.scale(scale, scale);
                canvas.drawBitmap(portrait, null, imageBounds, paint);
            }
            canvas.restore();
        }
    }
}
