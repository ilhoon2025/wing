package app.usewing.wing;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.PathInterpolator;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/** 두 화면(앱, 떠 있는 바)이 같이 쓰는 모양. */
final class Ui {
    static final int ORANGE = 0xFFF07848, DEEP = 0xFFC94A1E, CREAM = 0xFFFFF8F1;
    static final PathInterpolator SPRING = new PathInterpolator(.2f, 1.25f, .35f, 1f), OUT = new PathInterpolator(.2f, .8f, .2f, 1f);

    final Context c;
    final int back, card, ink, dim, field;
    private final float d;

    Ui(Context c) {
        this.c = c;
        d = c.getResources().getDisplayMetrics().density;
        back = c.getColor(R.color.back);
        card = c.getColor(R.color.card);
        ink = c.getColor(R.color.ink);
        dim = c.getColor(R.color.dim);
        field = c.getColor(R.color.field);
    }

    int dp(float v) { return Math.round(v * d); }

    GradientDrawable round(int color, float r) {
        GradientDrawable g = new GradientDrawable();
        g.setColor(color);
        g.setCornerRadius(dp(r));
        return g;
    }

    GradientDrawable sunset(float r) {
        GradientDrawable g = new GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, new int[]{0xFFF68B57, 0xFFEC6436});
        g.setCornerRadius(dp(r));
        return g;
    }

    Drawable press(Drawable base, float r) {
        return new RippleDrawable(ColorStateList.valueOf(Color.argb(40, 240, 120, 72)), base, round(Color.WHITE, r));
    }

    TextView text(String s, float size, int color, boolean bold) {
        TextView t = new TextView(c);
        t.setText(s);
        t.setTextSize(size);
        t.setTextColor(color);
        t.setLineSpacing(0, 1.18f);
        if (bold) t.setTypeface(Typeface.create("sans-serif", Typeface.BOLD));
        return t;
    }

    TextView button(String s, boolean main, View.OnClickListener l) {
        // 흰 글씨가 또렷하게 읽히도록 단추에는 짙은 주황을 쓴다
        TextView t = text(s, 15, main ? Color.WHITE : ink, true);
        t.setGravity(Gravity.CENTER);
        t.setMinHeight(dp(48));
        t.setPadding(dp(20), dp(10), dp(20), dp(10));
        t.setBackground(press(round(main ? DEEP : field, 24), 24));
        t.setAccessibilityDelegate(asButton);
        t.setOnClickListener(l);
        bounce(t);
        return t;
    }

    ImageView icon(int res, int color, String label, View.OnClickListener l) {
        ImageView i = new ImageView(c);
        i.setImageResource(res);
        i.setImageTintList(ColorStateList.valueOf(color));
        i.setScaleType(ImageView.ScaleType.CENTER_INSIDE);
        i.setPadding(dp(12), dp(12), dp(12), dp(12));
        i.setContentDescription(label);
        i.setBackground(press(null, 24));
        i.setAccessibilityDelegate(asButton);
        if (l != null) i.setOnClickListener(l);
        bounce(i);
        return i;
    }

    private static final View.AccessibilityDelegate asButton = new View.AccessibilityDelegate() {
        @Override public void onInitializeAccessibilityNodeInfo(View v, android.view.accessibility.AccessibilityNodeInfo n) {
            super.onInitializeAccessibilityNodeInfo(v, n);
            n.setClassName("android.widget.Button");
        }
    };

    /** 누르면 살짝 들어갔다가 튀어나온다. */
    static void bounce(View v) {
        v.setOnTouchListener((w, e) -> {
            int a = e.getActionMasked();
            if (a == android.view.MotionEvent.ACTION_DOWN) w.animate().scaleX(.94f).scaleY(.94f).setDuration(90).start();
            else if (a == android.view.MotionEvent.ACTION_UP || a == android.view.MotionEvent.ACTION_CANCEL) w.animate().scaleX(1).scaleY(1).setInterpolator(SPRING).setDuration(280).start();
            return false;
        });
    }

    LinearLayout box(boolean vertical) {
        LinearLayout l = new LinearLayout(c);
        l.setOrientation(vertical ? LinearLayout.VERTICAL : LinearLayout.HORIZONTAL);
        if (!vertical) l.setGravity(Gravity.CENTER_VERTICAL);
        return l;
    }

    LinearLayout.LayoutParams lay(int w, int h, float weight, int top) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(w, h, weight);
        p.topMargin = dp(top);
        return p;
    }

    LinearLayout.LayoutParams wide(int top) { return lay(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, 0, top); }
}
