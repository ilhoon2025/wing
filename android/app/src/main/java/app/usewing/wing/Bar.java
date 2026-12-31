package app.usewing.wing;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.SystemClock;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.Choreographer;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** 다른 앱 위에 떠 있는 바. 닫으면 동그란 날개, 열면 글과 말을 받는 알약이 된다. */
final class Bar {
    private static final int BASE = WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL | WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED;

    /** 그림자가 잘리지 않을 자리 */
    private static final int PAD = 14;

    private final WingService s;
    private final WindowManager wm;
    private Ui ui;
    private final WindowManager.LayoutParams at = new WindowManager.LayoutParams(WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY);
    private FrameLayout root;
    private LinearLayout pill, bubble, choice;
    private EditText input;
    private TextView say, doing;
    private ScrollView sayBox;
    private ImageView wing, act;
    private Marks marks;
    private boolean open, athome, typing, dodging, shown;
    private String mode = "idle", said = "";
    private boolean mic, hearing;
    private int keyboard = -1, sideX, sideY = -1;
    private boolean right = true;
    private final Runnable watch = this::draw;
    private ValueAnimator size, flap;
    /** 답을 다 읽었을 때쯤 풍선을 접고, 쓰는 중이 아니면 바도 날개로 되돌린다. */
    private final Runnable hush = () -> { if (open && !typing && !mic && input.length() == 0) shut(); else bubble(false); };

    Bar(WingService s) {
        this.s = s;
        wm = s.getSystemService(WindowManager.class);
        at.format = PixelFormat.TRANSLUCENT;
        at.setFitInsetsTypes(0);
        at.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
        at.setTitle("Wing");
        build();
        App.watchers.add(watch);
        draw();
    }

    // ── 만들기 ──

    private void build() {
        ui = new Ui(s);
        root = new FrameLayout(s) {
            @Override public boolean dispatchTouchEvent(MotionEvent e) {
                if (e.getActionMasked() == MotionEvent.ACTION_OUTSIDE) outside();
                return super.dispatchTouchEvent(e);
            }
            @Override public boolean dispatchKeyEvent(android.view.KeyEvent e) {
                if (e.getKeyCode() == android.view.KeyEvent.KEYCODE_BACK && e.getAction() == android.view.KeyEvent.ACTION_UP) { shut(); return true; }
                return super.dispatchKeyEvent(e);
            }
        };
        LinearLayout col = ui.box(true);
        col.setGravity(Gravity.CENTER_HORIZONTAL);
        root.addView(col, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL));
        col.setPadding(ui.dp(PAD), ui.dp(PAD), ui.dp(PAD), ui.dp(PAD));
        col.setClipToPadding(false);
        root.setClipChildren(false);

        bubble = ui.box(true);
        bubble.setBackground(ui.round(ui.card, 24));
        bubble.setElevation(ui.dp(5));
        bubble.setPadding(ui.dp(18), ui.dp(14), ui.dp(18), ui.dp(14));
        say = ui.text("", 15, ui.ink, false);
        say.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        sayBox = new ScrollView(s) {
            @Override protected void onMeasure(int w, int h) { super.onMeasure(w, View.MeasureSpec.makeMeasureSpec(ui.dp(220), View.MeasureSpec.AT_MOST)); }
        };
        sayBox.addView(say);
        bubble.addView(sayBox);
        choice = ui.box(false);
        TextView no = ui.button("안 할래요", false, v -> Core.send("answer", "0")), yes = ui.button("해도 돼요", true, v -> Core.send("answer", "1"));
        choice.addView(no, ui.lay(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1, 0));
        LinearLayout.LayoutParams g = ui.lay(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1, 0);
        g.leftMargin = ui.dp(8);
        choice.addView(yes, g);
        bubble.addView(choice, ui.wide(12));
        bubble.setVisibility(View.GONE);
        LinearLayout.LayoutParams bp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        bp.bottomMargin = ui.dp(8);
        col.addView(bubble, bp);

        pill = ui.box(false);
        pill.setElevation(ui.dp(6));
        wing = new ImageView(s);
        wing.setImageResource(R.drawable.wing);
        wing.setPadding(ui.dp(11), ui.dp(11), ui.dp(11), ui.dp(11));
        wing.setBackground(ui.sunset(24));
        wing.setOnTouchListener(new Drag());
        pill.addView(wing, new LinearLayout.LayoutParams(ui.dp(48), ui.dp(48)));
        input = new EditText(s);
        input.setBackground(null);
        input.setHint("무엇을 할까요?");
        input.setTextSize(16);
        input.setTextColor(ui.ink);
        input.setHintTextColor(ui.dim);
        input.setPadding(ui.dp(12), ui.dp(10), ui.dp(4), ui.dp(10));
        input.setMaxLines(4);
        input.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        input.setImeOptions(EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN);
        input.setOnTouchListener((v, e) -> { if (e.getActionMasked() == MotionEvent.ACTION_UP) type(); return false; });
        input.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence c, int a, int b, int d) {}
            @Override public void onTextChanged(CharSequence c, int a, int b, int d) {}
            @Override public void afterTextChanged(Editable e) { button(); resize(); }
        });
        pill.addView(input, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        doing = ui.text("", 15, ui.ink, false);
        doing.setSingleLine();
        doing.setEllipsize(android.text.TextUtils.TruncateAt.END);
        doing.setPadding(ui.dp(12), 0, ui.dp(4), 0);
        pill.addView(doing, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        act = ui.icon(R.drawable.mic, ui.ink, "말하기", v -> press());
        pill.addView(act, new LinearLayout.LayoutParams(ui.dp(48), ui.dp(48)));
        col.addView(pill, new LinearLayout.LayoutParams(ui.dp(56), ViewGroup.LayoutParams.WRAP_CONTENT));
        pill.setPadding(ui.dp(4), ui.dp(4), ui.dp(4), ui.dp(4));
        pill.setBackground(ui.round(ui.card, 28));
        place(false);
        wm.addView(root, at);
        shown = true;
        pill.setScaleX(.4f);
        pill.setScaleY(.4f);
        pill.animate().scaleX(1).scaleY(1).setInterpolator(Ui.SPRING).setDuration(420).start();
    }

    void rebuild() {
        String t = input.getText().toString();
        boolean was = open;
        wm.removeView(root);
        root = null;
        typing = false;
        said = "";
        build();
        input.setText(t);
        open = false;
        if (was) open(false);
        home(athome);
        draw();
    }

    void close() {
        App.watchers.remove(watch);
        App.main.removeCallbacks(hush);
        if (flap != null) flap.cancel();
        if (shown) wm.removeView(root);
        if (marks != null) wm.removeView(marks);
        shown = false;
        marks = null;
    }

    // ── 자리 ──

    private int full() { return Math.min(s.screen().width() - ui.dp(2 * PAD), ui.dp(560)); }

    private void place(boolean update) {
        Rect r = s.screen();
        at.flags = BASE | (typing ? 0 : WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE) | (dodging ? WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE : 0);
        at.softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING;
        if (open) {
            at.gravity = Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL;
            at.width = Math.min(r.width(), full() + ui.dp(2 * PAD));
            at.x = 0;
            at.y = keyboard > 0 ? r.height() - keyboard : ui.dp(40);
        } else {
            at.gravity = Gravity.TOP | Gravity.LEFT;
            at.width = ViewGroup.LayoutParams.WRAP_CONTENT;
            if (sideY < 0) sideY = r.height() * 6 / 10;
            sideX = right ? r.width() - ui.dp(56 + 2 * PAD - 6) : -ui.dp(6);
            at.x = sideX;
            at.y = Math.max(ui.dp(40), Math.min(keyboard > 0 ? keyboard - ui.dp(150) : r.height() - ui.dp(120), sideY));
        }
        at.height = ViewGroup.LayoutParams.WRAP_CONTENT;
        if (update && shown) wm.updateViewLayout(root, at);
    }

    void keyboard(int top) {
        if (top == keyboard || !shown) return;
        keyboard = top;
        place(true);
    }

    /** 글 길이에 맞춰 알약이 늘고 준다. */
    private void resize() {
        int to = ui.dp(56);
        if (open) {
            TextView t = input.getVisibility() == View.VISIBLE ? input : doing;
            // 안내 글이 줄바꿈되면 글을 쓰는 중에도 높이가 늘어나므로 둘 중 긴 쪽에 맞춘다
            float w = Math.max(wide(t, t.getText()), wide(t, t.getHint()));
            to = Math.max(ui.dp(210), Math.min(full(), Math.round(w) + ui.dp(134)));
        }
        int from = pill.getLayoutParams().width;
        if (size != null) size.cancel();
        if (from == to) return;
        size = ValueAnimator.ofInt(from, to).setDuration(320);
        size.setInterpolator(Ui.OUT);
        size.addUpdateListener(a -> { pill.getLayoutParams().width = (int) a.getAnimatedValue(); pill.requestLayout(); });
        size.start();
    }

    private static float wide(TextView t, CharSequence s) { return s == null ? 0 : t.getPaint().measureText(s.toString()); }

    private void open(boolean type) {
        if (!open) {
            open = true;
            root.setVisibility(View.VISIBLE);
            button();
            place(true);
            resize();
            act.setAlpha(0f);
            act.animate().alpha(1).setDuration(260).start();
        }
        if (type) type();
    }

    private void shut() {
        rest();
        open = false;
        bubble(false);
        button();
        place(true);
        resize();
        home(athome);
    }

    private void type() {
        if (typing || !mode.equals("idle")) return;
        typing = true;
        place(true);
        input.requestFocus();
        input.postDelayed(() -> s.getSystemService(InputMethodManager.class).showSoftInput(input, 0), 60);
    }

    /** 자판과 포커스를 놓는다. */
    private void rest() {
        if (!typing) return;
        typing = false;
        s.getSystemService(InputMethodManager.class).hideSoftInputFromWindow(input.getWindowToken(), 0);
        input.clearFocus();
        place(true);
    }

    private void outside() {
        rest();
        if (s.isMine() || mode.equals("idle")) return;
        // 일하는 중에 사용자가 화면을 만지면 손을 뗀다
        Core.send("touched", "");
    }

    // ── 엔진이 부르는 것 ──

    private static void onMain(Runnable r, int wait) {
        CountDownLatch end = new CountDownLatch(1);
        App.main.post(() -> { try { r.run(); } finally { end.countDown(); } });
        try {
            end.await(wait, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {}
    }

    void leave() {
        boolean was = typing;
        onMain(this::rest, 500);
        if (was) SystemClock.sleep(200);
    }

    void dodge(boolean on) {
        onMain(() -> { if (dodging != on && shown) { dodging = on; place(true); } }, 500);
        if (on) SystemClock.sleep(50);
    }

    /** 사진에 우리 것이 찍히지 않게 숨긴다. 화면에 실제로 반영될 때까지 기다린다. */
    void veil(boolean on) {
        if (!on) { App.main.post(() -> veiled(1)); return; }
        CountDownLatch end = new CountDownLatch(1);
        App.main.post(() -> {
            veiled(0);
            if (!shown) { end.countDown(); return; }
            root.getViewTreeObserver().registerFrameCommitCallback(() -> Choreographer.getInstance().postFrameCallback(b -> end.countDown()));
            root.invalidate();
        });
        try {
            end.await(1200, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {}
        SystemClock.sleep(34);
    }

    /** Wing 앱 화면을 보는 동안에는 단추를 가리지 않게 숨는다. */
    void home(boolean on) {
        athome = on;
        if (on && open && mode.equals("idle")) { shut(); return; }
        if (shown) root.setVisibility(on && !open ? View.GONE : View.VISIBLE);
    }

    private void veiled(float a) {
        if (!shown) return;
        root.setAlpha(a);
        if (marks != null) marks.setAlpha(a);
    }

    // ── 그리기 ──

    private void press() {
        String t = input.getText().toString().trim();
        if (!mode.equals("idle")) { Core.send("stop", ""); return; }
        if (!t.isEmpty()) {
            input.setText("");
            rest();
            Core.send("say", t);
        } else {
            rest();
            Core.send("mic", mic ? "0" : "1");
        }
    }

    private void button() {
        boolean busy = !mode.equals("idle"), text = input.length() > 0;
        int icon = busy ? R.drawable.stop : text ? R.drawable.up : mic ? R.drawable.mic_on : R.drawable.mic;
        act.setImageResource(icon);
        act.setContentDescription(busy ? "멈추기" : text ? "보내기" : mic ? "마이크 끄기" : "말하기");
        boolean hot = busy || text || mic;
        act.setImageTintList(android.content.res.ColorStateList.valueOf(hot ? Color.WHITE : ui.ink));
        act.setBackground(ui.press(hot ? ui.round(Ui.DEEP, 24) : null, 24));
        input.setVisibility(open && !busy ? View.VISIBLE : View.GONE);
        doing.setVisibility(open && busy ? View.VISIBLE : View.GONE);
        act.setVisibility(open ? View.VISIBLE : View.GONE);
        wing.setContentDescription(open ? "Wing 닫기" : "Wing 열기");
    }

    private void bubble(boolean on) {
        App.main.removeCallbacks(hush);
        if (on == (bubble.getVisibility() == View.VISIBLE)) return;
        if (!on) { bubble.setVisibility(View.GONE); return; }
        bubble.setVisibility(View.VISIBLE);
        bubble.setAlpha(0f);
        bubble.setTranslationY(ui.dp(18));
        bubble.setScaleX(.94f);
        bubble.setScaleY(.94f);
        bubble.animate().alpha(1).translationY(0).scaleX(1).scaleY(1).setInterpolator(Ui.SPRING).setDuration(380).start();
    }

    private void draw() {
        if (!shown) return;
        try {
            JSONObject v = new JSONObject(Core.view());
            String was = mode;
            boolean first = said.isEmpty();
            mode = v.optString("mode", "idle");
            mic = v.optBoolean("mic");
            String part = v.optString("hearing", "");
            hearing = !v.isNull("hearing") && !part.isEmpty();
            boolean busy = !mode.equals("idle");
            if (busy && was.equals("idle")) { rest(); open(false); }
            if (mic) open(false);
            String d = v.optString("doing", "");
            doing.setText(d.isEmpty() ? "생각하는 중" : d);
            input.setHint(hearing ? part : mic ? "듣고 있어요" : v.optBoolean("connecting") ? "연결하는 중" : "무엇을 할까요?");

            JSONArray log = v.optJSONArray("log");
            String last = "", who = "";
            if (log != null && log.length() > 0) {
                JSONArray l = log.getJSONArray(log.length() - 1);
                who = l.getString(0);
                last = l.getString(1);
            }
            String ask = v.isNull("confirm") ? "" : v.optString("confirm", "");
            String key = log == null ? "" : log.length() + ":" + last + ":" + ask;
            choice.setVisibility(ask.isEmpty() ? View.GONE : View.VISIBLE);
            if (!key.equals(said)) {
                said = key;
                boolean mine = who.equals("me") || last.isEmpty();
                if (!ask.isEmpty()) {
                    open(false);
                    say.setText(ask);
                    say.setTextColor(ui.ink);
                    bubble(true);
                } else if (!mine && !first) {
                    open(false);
                    say.setText(last);
                    say.setTextColor(who.equals("error") ? Ui.ORANGE : ui.ink);
                    bubble(true);
                    sayBox.post(() -> sayBox.fullScroll(View.FOCUS_DOWN));
                } else bubble(false);
            }
            // 답은 읽을 만큼 두었다가 접는다
            App.main.removeCallbacks(hush);
            if (!busy && ask.isEmpty() && bubble.getVisibility() == View.VISIBLE) App.main.postDelayed(hush, 6000 + say.length() * 70L);
            button();
            resize();
            float level = mic ? (float) Math.min(1, v.optDouble("level", 0) * 9) : 0;
            act.animate().scaleX(1 + level * .22f).scaleY(1 + level * .22f).setDuration(90).start();
            flap(busy);
            marks(v.optJSONArray("marks"));
        } catch (org.json.JSONException ignored) {}
    }

    /** 일하는 동안 날갯짓을 한다. */
    private void flap(boolean on) {
        if (on == (flap != null)) return;
        if (!on) {
            flap.cancel();
            flap = null;
            wing.animate().rotation(0).scaleX(1).scaleY(1).setInterpolator(Ui.SPRING).setDuration(400).start();
            return;
        }
        flap = ValueAnimator.ofFloat(0, 1).setDuration(620);
        flap.setRepeatCount(ValueAnimator.INFINITE);
        flap.setRepeatMode(ValueAnimator.REVERSE);
        flap.addUpdateListener(a -> { float t = (float) a.getAnimatedValue(); wing.setRotation(-10 + 20 * t); wing.setScaleY(1 - .08f * t); });
        flap.start();
    }

    private final class Drag implements View.OnTouchListener {
        private float x, y;
        private int bx, by;
        private boolean moved;

        @Override public boolean onTouch(View v, MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    x = e.getRawX(); y = e.getRawY(); bx = at.x; by = at.y; moved = false;
                    v.animate().scaleX(.9f).scaleY(.9f).setDuration(90).start();
                    return true;
                case MotionEvent.ACTION_MOVE:
                    if (!open && (moved || Math.hypot(e.getRawX() - x, e.getRawY() - y) > ViewConfiguration.get(s).getScaledTouchSlop())) {
                        moved = true;
                        at.x = bx + Math.round(e.getRawX() - x);
                        at.y = by + Math.round(e.getRawY() - y);
                        wm.updateViewLayout(root, at);
                    }
                    return true;
                case MotionEvent.ACTION_UP:
                    v.animate().scaleX(1).scaleY(1).setInterpolator(Ui.SPRING).setDuration(300).start();
                    if (moved) dock();
                    else { v.performClick(); if (open) shut(); else open(true); }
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
            right = at.x + ui.dp(42) > s.screen().width() / 2;
            sideY = at.y;
            int from = at.x, to = right ? s.screen().width() - ui.dp(56 + 2 * PAD - 6) : -ui.dp(6);
            ValueAnimator a = ValueAnimator.ofFloat(0, 1).setDuration(380);
            a.setInterpolator(Ui.SPRING);
            a.addUpdateListener(n -> { if (open || !shown) return; at.x = Math.round(from + (to - from) * (float) n.getAnimatedValue()); wm.updateViewLayout(root, at); });
            a.start();
        }
    }

    // ── 화면에 그려 주는 표시 ──

    private void marks(JSONArray l) {
        boolean any = l != null && l.length() > 0;
        if (!any) {
            if (marks != null) { wm.removeView(marks); marks = null; }
            return;
        }
        if (marks == null) {
            marks = new Marks(s);
            WindowManager.LayoutParams p = new WindowManager.LayoutParams(WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY);
            p.format = PixelFormat.TRANSLUCENT;
            p.flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED;
            p.setFitInsetsTypes(0);
            p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            wm.addView(marks, p);
        }
        marks.show(l);
    }

    private final class Marks extends View {
        private JSONArray l = new JSONArray();
        private String was = "";
        private float t = 1;
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);

        Marks(Context c) { super(c); }

        void show(JSONArray n) {
            if (n.toString().equals(was)) return;
            was = n.toString();
            l = n;
            ValueAnimator a = ValueAnimator.ofFloat(0, 1).setDuration(420);
            a.setInterpolator(Ui.OUT);
            a.addUpdateListener(v -> { t = (float) v.getAnimatedValue(); invalidate(); });
            a.start();
        }

        @Override protected void onDraw(Canvas c) {
            for (int i = 0; i < l.length(); i++) {
                JSONObject m = l.optJSONObject(i);
                JSONArray pts = m.optJSONArray("points");
                if (pts == null || pts.length() == 0) continue;
                float[] x = new float[pts.length()], y = new float[pts.length()];
                for (int k = 0; k < x.length; k++) { x[k] = (float) pts.optJSONArray(k).optDouble(0); y[k] = (float) pts.optJSONArray(k).optDouble(1); }
                int n = x.length - 1;
                p.setStyle(Paint.Style.STROKE);
                p.setStrokeCap(Paint.Cap.ROUND);
                p.setStrokeWidth(ui.dp(4));
                p.setColor(Ui.ORANGE);
                p.setAlpha(Math.round(255 * t));
                switch (m.optString("shape")) {
                    case "Circle": c.drawCircle(x[0], y[0], (float) m.optDouble("radius", 40) * (1.4f - .4f * t), p); break;
                    case "Box": if (n > 0) c.drawRoundRect(Math.min(x[0], x[n]), Math.min(y[0], y[n]), Math.max(x[0], x[n]), Math.max(y[0], y[n]), ui.dp(10), ui.dp(10), p); break;
                    case "Line":
                    case "Arrow":
                        if (n == 0) break;
                        for (int k = 0; k < n; k++) c.drawLine(x[k], y[k], x[k] + (x[k + 1] - x[k]) * t, y[k] + (y[k + 1] - y[k]) * t, p);
                        if (m.optString("shape").equals("Arrow")) {
                            double a = Math.atan2(y[n] - y[n - 1], x[n] - x[n - 1]);
                            for (int q = -1; q <= 1; q += 2) c.drawLine(x[n], y[n], x[n] - (float) Math.cos(a + q * .5) * ui.dp(16) * t, y[n] - (float) Math.sin(a + q * .5) * ui.dp(16) * t, p);
                        }
                        break;
                }
                String w = m.optString("text", "");
                if (w.isEmpty()) continue;
                p.setStyle(Paint.Style.FILL);
                p.setTextSize(ui.dp(15));
                float tw = p.measureText(w), h = ui.dp(32), pad = ui.dp(12);
                float bx = Math.max(ui.dp(8), Math.min(getWidth() - tw - 2 * pad - ui.dp(8), x[n] - tw / 2 - pad)), by = y[n] - (float) m.optDouble("radius", 0) - h - ui.dp(12);
                if (by < ui.dp(40)) by = y[n] + (float) m.optDouble("radius", 0) + ui.dp(12);
                p.setColor(Ui.DEEP);
                p.setAlpha(Math.round(255 * t));
                c.drawRoundRect(bx, by, bx + tw + 2 * pad, by + h, h / 2, h / 2, p);
                p.setColor(Color.WHITE);
                c.drawText(w, bx + pad, by + h / 2 + ui.dp(5), p);
            }
        }
    }
}
