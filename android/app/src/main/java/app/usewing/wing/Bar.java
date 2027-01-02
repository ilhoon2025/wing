package app.usewing.wing;

import android.animation.ValueAnimator;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.GradientDrawable;
import android.os.SystemClock;
import android.view.Choreographer;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowManager.LayoutParams;
import android.view.animation.PathInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * 다른 앱 위에 뜨는 창들. 바와 표시는 엔진이 컴퓨터와 같은 코드로 그리고, 여기서는 창을 놓고 터치와 자판만 넘긴다.
 * 그리는 창은 만질 수 없게 넓게 두고, 만지는 창은 바의 모양만큼만 두어 나머지 화면을 가리지 않는다.
 */
final class Bar {
    private static final int BASE = LayoutParams.FLAG_NOT_TOUCH_MODAL | LayoutParams.FLAG_LAYOUT_IN_SCREEN | LayoutParams.FLAG_LAYOUT_NO_LIMITS | LayoutParams.FLAG_HARDWARE_ACCELERATED;
    private static final int THROUGH = LayoutParams.FLAG_NOT_TOUCHABLE | LayoutParams.FLAG_NOT_FOCUSABLE;
    private static final PathInterpolator SPRING = new PathInterpolator(.2f, 1.25f, .35f, 1f);
    /** 엔진이 바 둘레에 두는 자리와 창의 높이. app.rs의 PAD, WINDOW와 같다 */
    private static final int PAD = 28, TALL = 500;

    private final WingService s;
    private final WindowManager wm;
    private final float d;
    private final Pane pane;
    private final Hand hand;
    private final LayoutParams paneAt = window(), handAt = window(), wingAt = window(), marksAt = window();
    private final ImageView wing;
    private final FrameLayout nest;
    private Pane marks;
    private final Runnable watch = this::changed;
    private boolean open, typing, dodging, right = true, closed;
    private int keyboard = -1, sideY = -1, downY = 14;
    private Rect touch = new Rect();
    private ValueAnimator flap;
    /** 바를 잡고 끄는 중이면 손가락과 창 사이의 거리 */
    private float[] grip;
    private float fingerX, fingerY;

    Bar(WingService s) {
        this.s = s;
        wm = s.getSystemService(WindowManager.class);
        d = s.getResources().getDisplayMetrics().density;
        pane = new Pane(s, Pane.BAR, this::scene);
        hand = new Hand(s, pane) {
            @Override public boolean onTouchEvent(MotionEvent e) { return held(e) || super.onTouchEvent(e); }
            @Override public boolean dispatchTouchEvent(MotionEvent e) {
                if (e.getActionMasked() == MotionEvent.ACTION_OUTSIDE) { outside(e.getEventTime()); return true; }
                return super.dispatchTouchEvent(e);
            }
            @Override public boolean onKeyPreIme(int code, KeyEvent e) {
                if (code != KeyEvent.KEYCODE_BACK) return super.onKeyPreIme(code, e);
                if (e.getAction() == KeyEvent.ACTION_UP) pane.text(6, "", 0, 0);
                return true;
            }
        };
        hand.setContentDescription("Wing 바");
        paneAt.flags = BASE | THROUGH;
        paneAt.gravity = handAt.gravity = wingAt.gravity = Gravity.TOP | Gravity.LEFT;
        marksAt.flags = BASE | THROUGH;
        marksAt.width = marksAt.height = ViewGroup.LayoutParams.MATCH_PARENT;

        wing = new ImageView(s);
        wing.setImageResource(R.drawable.wing);
        wing.setPadding(dp(12), dp(12), dp(12), dp(12));
        GradientDrawable g = new GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, new int[]{0xFFF68B57, 0xFFEC6436});
        g.setCornerRadius(dp(26));
        wing.setBackground(g);
        wing.setElevation(dp(6));
        wing.setContentDescription("Wing 열기");
        wing.setOnTouchListener(new Drag());
        nest = new FrameLayout(s);
        nest.setClipChildren(false);
        FrameLayout.LayoutParams p = new FrameLayout.LayoutParams(dp(52), dp(52), Gravity.CENTER);
        p.setMargins(dp(12), dp(12), dp(12), dp(12));
        nest.addView(wing, p);
        place();
        wm.addView(pane, paneAt);
        wm.addView(hand, handAt);
        wm.addView(nest, wingAt);
        pane.setVisibility(View.GONE);
        hand.setVisibility(View.GONE);
        pop();
        App.watchers.add(watch);
        Core.power(true);
        changed();
    }

    private static LayoutParams window() {
        LayoutParams p = new LayoutParams(LayoutParams.TYPE_ACCESSIBILITY_OVERLAY);
        p.format = PixelFormat.TRANSLUCENT;
        p.setFitInsetsTypes(0);
        p.layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
        p.softInputMode = LayoutParams.SOFT_INPUT_ADJUST_NOTHING;
        p.setTitle("Wing");
        return p;
    }

    private int dp(float v) { return Math.round(v * d); }

    void close() {
        closed = true;
        Core.power(false);
        App.watchers.remove(watch);
        if (flap != null) flap.cancel();
        wm.removeViewImmediate(pane);
        wm.removeViewImmediate(hand);
        wm.removeViewImmediate(nest);
        pane.free();
        if (marks != null) { wm.removeViewImmediate(marks); marks.free(); marks = null; }
    }

    // ── 자리 ──

    private void place() {
        Rect r = s.screen();
        int top = wm.getMaximumWindowMetrics().getWindowInsets().getInsetsIgnoringVisibility(WindowInsets.Type.statusBars() | WindowInsets.Type.displayCutout()).top;
        paneAt.width = r.width();
        paneAt.height = dp(TALL);
        paneAt.x = 0;
        paneAt.y = Math.max(top - dp(PAD), Math.min(r.height() - dp(PAD + 90), top + dp(downY - PAD)));
        pane.x = paneAt.x;
        pane.y = paneAt.y;
        reach();
        wingAt.width = wingAt.height = dp(76);
        if (sideY < 0) sideY = r.height() * 6 / 10;
        wingAt.x = right ? r.width() - dp(70) : -dp(6);
        wingAt.y = Math.max(top, Math.min(keyboard > 0 ? keyboard - dp(90) : r.height() - dp(120), sideY));
        wingAt.flags = BASE | LayoutParams.FLAG_NOT_FOCUSABLE | (dodging ? LayoutParams.FLAG_NOT_TOUCHABLE : 0);
    }

    /** 만지는 창을 바의 모양에 맞춘다. */
    private void reach() {
        handAt.x = paneAt.x + touch.left;
        handAt.y = paneAt.y + touch.top;
        handAt.width = Math.max(1, touch.width());
        handAt.height = Math.max(1, touch.height());
        handAt.flags = BASE | LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH | (typing ? 0 : LayoutParams.FLAG_NOT_FOCUSABLE) | (dodging ? LayoutParams.FLAG_NOT_TOUCHABLE : 0);
    }

    private void update() {
        if (closed) return;
        place();
        wm.updateViewLayout(pane, paneAt);
        wm.updateViewLayout(hand, handAt);
        wm.updateViewLayout(nest, wingAt);
        Pane.wake(Pane.BAR, 0);
    }

    void turned() { sideY = -1; update(); }

    void keyboard(int top) {
        if (top == keyboard || closed) return;
        keyboard = top;
        if (!open) update();
    }

    /** 엔진이 한 장면을 그린 뒤. */
    private void scene(int ime, Rect r, boolean grabbed) {
        if (closed) return;
        boolean type = open && ime != 0, moved = !r.equals(touch) || type != typing;
        touch = r;
        typing = type;
        if (moved) { reach(); wm.updateViewLayout(hand, handAt); }
        hand.ime(type ? ime : 0);
        if (grabbed && grip == null) {
            grip = new float[]{fingerY - paneAt.y, 0};
            pane.touch(3, fingerX, fingerY - paneAt.y);
        }
    }

    /** 바의 빈 곳을 잡고 위아래로 옮긴다. */
    private boolean held(MotionEvent e) {
        fingerX = e.getRawX();
        fingerY = e.getRawY();
        if (grip == null) return false;
        int a = e.getActionMasked();
        if (a == MotionEvent.ACTION_MOVE) {
            int top = wm.getMaximumWindowMetrics().getWindowInsets().getInsetsIgnoringVisibility(WindowInsets.Type.statusBars() | WindowInsets.Type.displayCutout()).top;
            downY = Math.max(0, Math.round((fingerY - grip[0] - top) / d) + PAD);
            update();
        } else if (a != MotionEvent.ACTION_DOWN) grip = null;
        return a != MotionEvent.ACTION_DOWN;
    }

    private void outside(long at) {
        if (s.isMine(at)) return;
        if ((Core.state() & Core.BUSY) != 0) Core.send("touched", "");
        else pane.text(6, "", 0, 0);
    }

    // ── 엔진이 부르는 것 ──

    /** 날개를 접고 바를 편다. */
    void show() {
        if (closed || open) return;
        open = true;
        pane.setVisibility(View.VISIBLE);
        hand.setVisibility(View.VISIBLE);
        update();
        wing.animate().cancel();
        wing.animate().scaleX(0).scaleY(0).setDuration(160).withEndAction(() -> { if (open) nest.setVisibility(View.GONE); }).start();
    }

    void hide() {
        if (closed || !open) return;
        open = typing = false;
        hand.ime(0);
        pane.setVisibility(View.GONE);
        hand.setVisibility(View.GONE);
        new Thread(s::drop).start();
        nest.setVisibility(View.VISIBLE);
        update();
        pop();
    }

    private void pop() {
        wing.animate().cancel();
        wing.setScaleX(.3f);
        wing.setScaleY(.3f);
        wing.animate().scaleX(1).scaleY(1).setInterpolator(SPRING).setDuration(420).start();
    }

    private void changed() {
        if (closed) return;
        boolean need = (Core.state() & Core.MARKS) != 0;
        if (need && marks == null) {
            marks = new Pane(s, Pane.MARKS, (i, r, g) -> {});
            wm.addView(marks, marksAt);
        } else if (!need && marks != null) {
            wm.removeViewImmediate(marks);
            marks.free();
            marks = null;
        }
        Pane.wake(Pane.BAR, 0);
        Pane.wake(Pane.MARKS, 0);
        Pane.wake(Pane.SETTINGS, 0);
    }

    private static void onMain(Runnable r) {
        CountDownLatch end = new CountDownLatch(1);
        App.main.post(() -> { try { r.run(); } finally { end.countDown(); } });
        try {
            end.await(500, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {}
    }

    /** 자판과 포커스를 놓아 아래 앱이 받게 한다. */
    void leave() {
        boolean[] was = {false};
        onMain(() -> {
            was[0] = typing;
            if (!typing || closed) return;
            typing = false;
            hand.ime(0);
            pane.text(5, "", 0, 0);
            reach();
            wm.updateViewLayout(hand, handAt);
        });
        if (was[0]) SystemClock.sleep(200);
    }

    void dodge(boolean on) {
        onMain(() -> { if (dodging != on) { dodging = on; update(); } });
        if (on) SystemClock.sleep(50);
    }

    /** 사진에 우리 것이 찍히지 않게 숨긴다. 화면에 실제로 반영될 때까지 기다린다. */
    void veil(boolean on) {
        if (!on) { App.main.post(() -> veiled(1)); return; }
        CountDownLatch end = new CountDownLatch(1);
        App.main.post(() -> {
            veiled(0);
            View v = open ? pane : nest;
            if (closed) { end.countDown(); return; }
            v.getViewTreeObserver().registerFrameCommitCallback(() -> Choreographer.getInstance().postFrameCallback(b -> end.countDown()));
            v.invalidate();
        });
        try {
            end.await(1200, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {}
        SystemClock.sleep(34);
    }

    private void veiled(float a) {
        pane.setAlpha(a);
        nest.setAlpha(a);
        if (marks != null) marks.setAlpha(a);
    }

    // ── 날개 ── 컴퓨터의 단축키 대신이다

    private final class Drag implements View.OnTouchListener {
        private float x, y;
        private int bx, by;
        private boolean moved;

        @Override public boolean onTouch(View v, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    x = e.getRawX(); y = e.getRawY(); bx = wingAt.x; by = wingAt.y; moved = false;
                    s.still(paneAt.x + paneAt.width / 2, paneAt.y + dp(PAD + 24));
                    v.animate().scaleX(.88f).scaleY(.88f).setDuration(90).start();
                    return true;
                case MotionEvent.ACTION_MOVE:
                    if (moved || Math.hypot(e.getRawX() - x, e.getRawY() - y) > ViewConfiguration.get(s).getScaledTouchSlop()) {
                        moved = true;
                        wingAt.x = bx + Math.round(e.getRawX() - x);
                        wingAt.y = by + Math.round(e.getRawY() - y);
                        wm.updateViewLayout(nest, wingAt);
                    }
                    return true;
                case MotionEvent.ACTION_UP:
                    v.animate().scaleX(1).scaleY(1).setInterpolator(SPRING).setDuration(300).start();
                    if (moved) dock(); else { v.performClick(); Core.send("summon", ""); }
                    return true;
                case MotionEvent.ACTION_CANCEL:
                    v.animate().scaleX(1).scaleY(1).setDuration(200).start();
                    if (moved) dock();
                    return true;
            }
            return false;
        }

        /** 가까운 쪽 가장자리에 붙는다. */
        private void dock() {
            int wide = s.screen().width(), from = wingAt.x;
            right = from + dp(38) > wide / 2;
            sideY = wingAt.y;
            int to = right ? wide - dp(70) : -dp(6);
            ValueAnimator a = ValueAnimator.ofFloat(0, 1).setDuration(380);
            a.setInterpolator(SPRING);
            a.addUpdateListener(n -> { if (closed) return; wingAt.x = Math.round(from + (to - from) * (float) n.getAnimatedValue()); wm.updateViewLayout(nest, wingAt); });
            a.start();
        }
    }
}
