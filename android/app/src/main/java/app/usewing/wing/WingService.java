package app.usewing.wing;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.GestureDescription;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.media.AudioManager;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.Display;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction;
import android.view.accessibility.AccessibilityWindowInfo;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.ByteBuffer;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;

/** 화면을 읽고 대신 누르는 곳. size부터 shot까지는 엔진의 스레드에서 불린다. */
public final class WingService extends AccessibilityService {
    static volatile WingService me;
    static boolean home;
    Bar bar;
    /** 이때까지는 내가 누른 것이라 사용자의 손으로 보지 않는다 */
    private volatile long mine;
    private long lastShot;

    @Override protected void onServiceConnected() {
        me = this;
        bar = new Bar(this);
        bar.home(home);
        App.changed();
    }

    @Override public boolean onUnbind(android.content.Intent i) {
        off();
        return super.onUnbind(i);
    }

    @Override public void onDestroy() {
        off();
        super.onDestroy();
    }

    private void off() {
        if (me == this) me = null;
        Core.send("stop", "");
        if (bar != null) { bar.close(); bar = null; }
        App.changed();
    }

    @Override public void onInterrupt() {}

    @Override public void onAccessibilityEvent(AccessibilityEvent e) {
        if (bar != null) bar.keyboard(keyboardTop());
    }

    @Override public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (bar != null) bar.rebuild();
    }

    boolean isMine() { return SystemClock.uptimeMillis() < mine; }

    private int keyboardTop() {
        for (AccessibilityWindowInfo w : getWindows()) {
            if (w.getType() != AccessibilityWindowInfo.TYPE_INPUT_METHOD) continue;
            Rect r = new Rect();
            w.getBoundsInScreen(r);
            if (r.height() > 200) return r.top;
        }
        return -1;
    }

    Rect screen() {
        return getSystemService(WindowManager.class).getMaximumWindowMetrics().getBounds();
    }

    String size() throws Exception {
        Rect r = screen();
        return new JSONObject().put("w", r.width()).put("h", r.height()).toString();
    }

    // ── 읽기 ──

    private static String word(CharSequence c) {
        if (c == null) return "";
        String s = c.toString().replaceAll("\\s+", " ").trim();
        return s.length() > 80 ? s.substring(0, 80) : s;
    }

    private static String own(AccessibilityNodeInfo n) {
        String s = word(n.getContentDescription());
        if (s.isEmpty() && !n.isPassword()) s = word(n.getText());
        if (s.isEmpty()) s = word(n.getHintText());
        return s;
    }

    /** 이름이 없으면 안에 든 글로 이름을 삼는다. */
    private static String name(AccessibilityNodeInfo n, int deep) {
        String s = own(n);
        if (!s.isEmpty() || deep == 0) return s;
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < n.getChildCount() && b.length() < 60; i++) {
            AccessibilityNodeInfo c = n.getChild(i);
            if (c == null || !c.isVisibleToUser()) continue;
            String t = name(c, deep - 1);
            if (!t.isEmpty()) b.append(b.length() > 0 ? " " : "").append(t);
        }
        return word(b);
    }

    private static String kind(AccessibilityNodeInfo n) {
        String c = String.valueOf(n.getClassName());
        if (n.isEditable()) return "입력칸";
        if (n.isCheckable()) return c.contains("Radio") ? "선택" : "체크";
        if (c.contains("SeekBar")) return "조절";
        if (c.contains("Tab")) return "탭";
        if (c.contains("Button")) return "단추";
        return n.isClickable() || n.isLongClickable() ? "항목" : null;
    }

    private void walk(AccessibilityNodeInfo n, int max, Rect all, JSONArray out, int[] budget) throws Exception {
        if (n == null || out.length() >= max || budget[0]-- <= 0 || !n.isVisibleToUser()) return;
        String k = n.isEnabled() ? kind(n) : null;
        if (k != null) {
            Rect r = new Rect();
            n.getBoundsInScreen(r);
            if (r.intersect(all) && r.width() > 4 && r.height() > 4) {
                String t = name(n, 4);
                if (!t.isEmpty() || k.equals("입력칸")) out.put(new JSONObject().put("kind", k).put("name", t).put("area", new JSONArray().put(r.left).put(r.top).put(r.width()).put(r.height())));
            }
        }
        for (int i = 0; i < n.getChildCount(); i++) walk(n.getChild(i), max, all, out, budget);
    }

    String nodes(int max) throws Exception {
        JSONArray out = new JSONArray();
        int[] budget = {4000};
        for (AccessibilityWindowInfo w : getWindows()) {
            int t = w.getType();
            if (t == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY || t == AccessibilityWindowInfo.TYPE_INPUT_METHOD) continue;
            walk(w.getRoot(), max, screen(), out, budget);
        }
        return out.toString();
    }

    /** 화면의 단추가 나타나서 더 바뀌지 않을 때까지 ms만큼 기다린다. 다 떴으면 "2", 바뀌는 중이면 "1", 앱 창이 아직 없으면 "0". */
    String settle(long ms) throws Exception {
        long end = SystemClock.uptimeMillis() + ms;
        String was = null;
        while (true) {
            String now = front() + nodes(60);
            if (now.equals(was) && !now.endsWith("[]")) return "2";
            was = now;
            if (SystemClock.uptimeMillis() >= end) return getRootInActiveWindow() == null ? "0" : "1";
            SystemClock.sleep(150);
        }
    }

    private static String spot(AccessibilityNodeInfo n) throws Exception {
        return n == null ? "" : new JSONObject().put("name", name(n, 3)).put("password", n.isPassword()).toString();
    }

    private AccessibilityNodeInfo under(AccessibilityNodeInfo n, int x, int y, int[] budget) {
        if (n == null || budget[0]-- <= 0 || !n.isVisibleToUser()) return null;
        for (int i = n.getChildCount() - 1; i >= 0; i--) {
            AccessibilityNodeInfo f = under(n.getChild(i), x, y, budget);
            if (f != null) return f;
        }
        Rect r = new Rect();
        n.getBoundsInScreen(r);
        return r.contains(x, y) && (kind(n) != null || !own(n).isEmpty()) ? n : null;
    }

    String at(int x, int y) throws Exception {
        for (AccessibilityWindowInfo w : getWindows()) {
            if (w.getType() == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY) continue;
            Rect r = new Rect();
            w.getBoundsInScreen(r);
            if (r.contains(x, y)) return spot(under(w.getRoot(), x, y, new int[]{4000}));
        }
        return "";
    }

    private AccessibilityNodeInfo focus() {
        for (AccessibilityWindowInfo w : getWindows()) {
            if (w.getType() == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY) continue;
            AccessibilityNodeInfo root = w.getRoot();
            AccessibilityNodeInfo f = root == null ? null : root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
            if (f != null && f.isEditable()) return f;
        }
        return null;
    }

    String focused() throws Exception { return spot(focus()); }

    private AccessibilityWindowInfo top() {
        AccessibilityWindowInfo found = null;
        for (AccessibilityWindowInfo w : getWindows()) {
            if (w.getType() != AccessibilityWindowInfo.TYPE_APPLICATION) continue;
            if (w.isActive()) return w;
            if (found == null) found = w;
        }
        return found;
    }

    String front() throws Exception {
        AccessibilityWindowInfo w = top();
        AccessibilityNodeInfo root = w == null ? null : w.getRoot();
        String id = root == null ? "" : String.valueOf(root.getPackageName());
        String label = id;
        try {
            PackageManager pm = getPackageManager();
            label = pm.getApplicationLabel(pm.getApplicationInfo(id, 0)).toString();
        } catch (PackageManager.NameNotFoundException ignored) {}
        String t = w == null ? "" : word(w.getTitle());
        return new JSONObject().put("app", id).put("title", t.isEmpty() || t.equals(label) ? label : label + " · " + t).toString();
    }

    // ── 누르기 ──

    String touch(JSONObject o) throws Exception {
        JSONArray p = o.getJSONArray("path");
        long ms = o.getLong("ms");
        Path path = new Path();
        Rect s = screen();
        for (int i = 0; i < p.length(); i++) {
            float x = Math.max(0, Math.min(s.width() - 1, p.getJSONArray(i).getInt(0)));
            float y = Math.max(0, Math.min(s.height() - 1, p.getJSONArray(i).getInt(1)));
            if (i == 0) path.moveTo(x, y); else path.lineTo(x, y);
        }
        GestureDescription g = new GestureDescription.Builder().addStroke(new GestureDescription.StrokeDescription(path, 0, Math.max(1, ms))).build();
        CountDownLatch end = new CountDownLatch(1);
        boolean[] ok = {false};
        mine = SystemClock.uptimeMillis() + ms + 1500;
        boolean sent = dispatchGesture(g, new GestureResultCallback() {
            @Override public void onCompleted(GestureDescription d) { ok[0] = true; end.countDown(); }
            @Override public void onCancelled(GestureDescription d) { end.countDown(); }
        }, App.main);
        if (sent) end.await(ms + 1500, TimeUnit.MILLISECONDS);
        mine = SystemClock.uptimeMillis() + 250;
        return ok[0] ? "" : "!화면을 누르지 못했어요";
    }

    // ── 쓰기 ──

    /** 막 누른 칸은 포커스를 받기까지 조금 걸린다. */
    private AccessibilityNodeInfo field() {
        for (int i = 0; i < 15; i++) {
            AccessibilityNodeInfo f = focus();
            if (f != null) return f;
            SystemClock.sleep(80);
        }
        return null;
    }

    private static String have(AccessibilityNodeInfo f) {
        return f.isShowingHintText() || f.getText() == null ? "" : f.getText().toString();
    }

    private static boolean set(AccessibilityNodeInfo f, String t) {
        Bundle b = new Bundle();
        b.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, t);
        if (!f.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, b)) return false;
        select(f, t.length(), t.length());
        return true;
    }

    private static void select(AccessibilityNodeInfo f, int from, int to) {
        Bundle b = new Bundle();
        b.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, from);
        b.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, to);
        f.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, b);
    }

    String type(String t) {
        AccessibilityNodeInfo f = field();
        if (f == null) return "!글을 쓸 칸이 없어요. 입력칸을 먼저 누르세요";
        if (f.isPassword()) return "!비밀번호 칸에는 쓰지 않아요";
        String was = have(f);
        int a = f.getTextSelectionStart(), b = f.getTextSelectionEnd();
        // 골라 둔 글이 있으면 바꿔 쓴다
        if (a >= 0 && b > a && b <= was.length()) return set(f, was.substring(0, a) + t + was.substring(b)) ? "" : "!이 칸에는 글을 쓸 수 없어요";
        if (set(f, was + t)) return "";
        ClipboardManager c = getSystemService(ClipboardManager.class);
        c.setPrimaryClip(ClipData.newPlainText("", t));
        return f.performAction(AccessibilityNodeInfo.ACTION_PASTE) ? "" : "!이 칸에는 글을 쓸 수 없어요";
    }

    String key(String k) {
        AudioManager audio = getSystemService(AudioManager.class);
        switch (k) {
            case "back": return global(GLOBAL_ACTION_BACK);
            case "home": return global(GLOBAL_ACTION_HOME);
            case "recents": return global(GLOBAL_ACTION_RECENTS);
            case "notifications": return global(GLOBAL_ACTION_NOTIFICATIONS);
            case "hide": return keyboardTop() < 0 ? "" : global(GLOBAL_ACTION_BACK);
            case "volumeup": audio.adjustVolume(AudioManager.ADJUST_RAISE, AudioManager.FLAG_SHOW_UI); return "";
            case "volumedown": audio.adjustVolume(AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI); return "";
            case "mute": audio.adjustVolume(AudioManager.ADJUST_TOGGLE_MUTE, AudioManager.FLAG_SHOW_UI); return "";
        }
        AccessibilityNodeInfo f = field();
        if (f == null) return "!글을 쓰는 칸이 없어요. 입력칸을 먼저 누르세요";
        String t = have(f);
        boolean ok = switch (k) {
            case "enter" -> f.performAction(AccessibilityAction.ACTION_IME_ENTER.getId());
            case "clear" -> set(f, "");
            case "erase" -> {
                int a = f.getTextSelectionStart(), b = f.getTextSelectionEnd();
                if (a >= 0 && b > a && b <= t.length()) yield set(f, t.substring(0, a) + t.substring(b));
                yield set(f, t.isEmpty() ? "" : t.substring(0, t.offsetByCodePoints(t.length(), -1)));
            }
            case "all" -> { select(f, 0, t.length()); yield true; }
            case "copy" -> f.performAction(AccessibilityNodeInfo.ACTION_COPY);
            case "cut" -> f.performAction(AccessibilityNodeInfo.ACTION_CUT);
            case "paste" -> f.performAction(AccessibilityNodeInfo.ACTION_PASTE);
            default -> false;
        };
        return ok ? "" : "!이 칸에서는 할 수 없어요. 화면의 단추를 누르세요";
    }

    private String global(int a) { return performGlobalAction(a) ? "" : "!할 수 없었어요"; }

    // ── 찍기 ──

    /** 바를 잠깐 숨기고 찍어서 원하는 크기의 RGBA로 돌려준다. */
    synchronized byte[] shot(int x, int y, int w, int h, int toW, int toH) {
        Bitmap b = null;
        bar.veil(true);
        try {
            for (int i = 0; i < 4 && b == null; i++) {
                // 안드로이드는 1초에 세 번까지만 찍게 해 준다
                long wait = lastShot + 340 - SystemClock.uptimeMillis();
                if (wait > 0) SystemClock.sleep(wait);
                b = take();
                lastShot = SystemClock.uptimeMillis();
            }
        } finally {
            bar.veil(false);
        }
        if (b == null) return null;
        Bitmap out = Bitmap.createBitmap(toW, toH, Bitmap.Config.ARGB_8888);
        new Canvas(out).drawBitmap(b, new Rect(x, y, x + w, y + h), new Rect(0, 0, toW, toH), new Paint(Paint.FILTER_BITMAP_FLAG));
        ByteBuffer buf = ByteBuffer.allocate(toW * toH * 4);
        out.copyPixelsToBuffer(buf);
        out.recycle();
        b.recycle();
        return buf.array();
    }

    private Bitmap take() {
        CountDownLatch end = new CountDownLatch(1);
        AtomicReference<Bitmap> got = new AtomicReference<>();
        takeScreenshot(Display.DEFAULT_DISPLAY, Runnable::run, new TakeScreenshotCallback() {
            @Override public void onSuccess(ScreenshotResult r) {
                try (var hw = r.getHardwareBuffer()) {
                    Bitmap b = Bitmap.wrapHardwareBuffer(hw, r.getColorSpace());
                    // 그리려면 보통 메모리로 옮겨야 한다
                    if (b != null) { got.set(b.copy(Bitmap.Config.ARGB_8888, false)); b.recycle(); }
                } finally {
                    end.countDown();
                }
            }
            @Override public void onFailure(int e) { end.countDown(); }
        });
        try {
            end.await(2, TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {}
        return got.get();
    }
}
