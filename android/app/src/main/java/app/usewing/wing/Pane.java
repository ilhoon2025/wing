package app.usewing.wing;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Rect;
import android.graphics.SurfaceTexture;
import android.opengl.EGL14;
import android.opengl.EGLConfig;
import android.opengl.EGLContext;
import android.opengl.EGLDisplay;
import android.opengl.EGLSurface;
import android.os.Handler;
import android.os.HandlerThread;
import android.view.Choreographer;
import android.view.TextureView;

import java.util.Arrays;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** 엔진이 그리는 그림판. 화면이 움직이는 동안에만 다시 그린다. */
final class Pane extends TextureView implements TextureView.SurfaceTextureListener {
    static final int BAR = 0, SETTINGS = 1, MARKS = 2;
    private static final Pane[] all = new Pane[3];

    /** 장면마다 바뀐 것: 자판(0 없음 1 글 2 비밀번호 3 여러 줄), 만질 수 있는 자리, 끌기 시작. 화면 스레드에서 불린다. */
    interface Out { void scene(int ime, Rect touch, boolean grabbed); }

    private final int kind;
    private final Out out;
    private final HandlerThread thread;
    private final Handler gl;
    /** 창이 화면에서 놓인 자리와 가려진 가장자리 */
    volatile int x, y;
    volatile Rect inset = new Rect();

    private EGLDisplay display;
    private EGLConfig config;
    private EGLContext context;
    private EGLSurface surface = EGL14.EGL_NO_SURFACE;
    private long pane;
    private int w, h;
    private boolean queued;
    private long due = Long.MAX_VALUE;
    private final float[] at = new float[10], give = new float[7], was = new float[7];
    private final Runnable late = this::next;
    private final Choreographer.FrameCallback draw = t -> { queued = false; frame(); };

    Pane(Context c, int kind, Out out) {
        super(c);
        this.kind = kind;
        this.out = out;
        setOpaque(kind == SETTINGS);
        setSurfaceTextureListener(this);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        thread = new HandlerThread("그림 " + kind, android.os.Process.THREAD_PRIORITY_DISPLAY);
        thread.start();
        gl = new Handler(thread.getLooper());
        synchronized (all) { all[kind] = this; }
    }

    /** 엔진이 다시 그려 달라고 할 때. 아무 스레드에서나 불린다. */
    static void wake(int kind, long ms) {
        Pane p;
        synchronized (all) { p = all[kind]; }
        if (p != null) p.gl.post(() -> p.later(ms));
    }

    void touch(int what, float x, float y) { gl.post(() -> { if (pane != 0) { Core.paneTouch(pane, what, x, y); later(0); } }); }

    void text(int what, String s, int before, int after) { gl.post(() -> { if (pane != 0) { Core.paneText(pane, what, s, before, after); later(0); } }); }

    /** 설정을 처음부터 다시 연다. */
    void again() { gl.post(() -> { if (pane != 0) { Core.paneAgain(pane, true); later(0); } }); }

    /** 다 쓴 그림판을 치운다. */
    void free() {
        synchronized (all) { if (all[kind] == this) all[kind] = null; }
        gl.post(() -> {
            gl.removeCallbacks(late);
            if (context != null) {
                if (pane != 0) {
                    EGLSurface s = surface == EGL14.EGL_NO_SURFACE ? EGL14.eglCreatePbufferSurface(display, config, new int[]{EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE}, 0) : surface;
                    EGL14.eglMakeCurrent(display, s, s, context);
                    Core.paneFree(pane);
                    pane = 0;
                }
                EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT);
                EGL14.eglDestroyContext(display, context);
                context = null;
            }
            thread.quitSafely();
        });
    }

    // ── 장면 ── 모두 GL 스레드

    private void later(long ms) {
        if (surface == EGL14.EGL_NO_SURFACE || queued) return;
        if (ms <= 16) { gl.removeCallbacks(late); next(); return; }
        long t = android.os.SystemClock.uptimeMillis() + ms;
        if (t >= due) return;
        gl.removeCallbacks(late);
        due = t;
        gl.postDelayed(late, ms);
    }

    private void next() {
        due = Long.MAX_VALUE;
        if (queued || surface == EGL14.EGL_NO_SURFACE) return;
        queued = true;
        Choreographer.getInstance().postFrameCallback(draw);
    }

    private void frame() {
        if (surface == EGL14.EGL_NO_SURFACE || pane == 0) return;
        Configuration c = getResources().getConfiguration();
        Rect i = inset;
        at[0] = w; at[1] = h; at[2] = getResources().getDisplayMetrics().density;
        at[3] = (c.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES ? 1 : 0;
        at[4] = x; at[5] = y; at[6] = i.left; at[7] = i.top; at[8] = i.right; at[9] = i.bottom;
        Core.paneFrame(pane, at, give);
        EGL14.eglSwapBuffers(display, surface);
        float wait = give[0];
        give[0] = 0;
        if (!Arrays.equals(give, was)) {
            System.arraycopy(give, 0, was, 0, give.length);
            int ime = (int) give[1];
            Rect r = new Rect((int) give[2], (int) give[3], (int) give[4], (int) give[5]);
            boolean g = give[6] > 0;
            App.main.post(() -> out.scene(ime, r, g));
        }
        later((long) wait);
    }

    private void open(SurfaceTexture t) {
        if (context == null) {
            display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);
            EGL14.eglInitialize(display, new int[1], 0, new int[1], 0);
            EGLConfig[] found = new EGLConfig[1];
            int[] want = {EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8, EGL14.EGL_RENDERABLE_TYPE, 0x40, EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT | EGL14.EGL_PBUFFER_BIT, EGL14.EGL_NONE};
            EGL14.eglChooseConfig(display, want, 0, found, 0, 1, new int[1], 0);
            config = found[0];
            context = EGL14.eglCreateContext(display, config, EGL14.EGL_NO_CONTEXT, new int[]{EGL14.EGL_CONTEXT_CLIENT_VERSION, 3, EGL14.EGL_NONE}, 0);
        }
        surface = EGL14.eglCreateWindowSurface(display, config, t, new int[]{EGL14.EGL_NONE}, 0);
        if (!EGL14.eglMakeCurrent(display, surface, surface, context)) {
            android.util.Log.e("Wing", "그림판을 켜지 못했어요: " + EGL14.eglGetError());
            surface = EGL14.EGL_NO_SURFACE;
            return;
        }
        if (pane == 0) pane = Core.paneNew(kind);
        queued = false;
        due = Long.MAX_VALUE;
        Arrays.fill(was, -1);
        next();
    }

    @Override public void onSurfaceTextureAvailable(SurfaceTexture t, int w, int h) {
        gl.post(() -> { this.w = w; this.h = h; open(t); });
    }

    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture t, int w, int h) {
        gl.post(() -> { this.w = w; this.h = h; later(0); });
    }

    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture t) {
        CountDownLatch end = new CountDownLatch(1);
        boolean sent = gl.post(() -> {
            if (surface != EGL14.EGL_NO_SURFACE) {
                EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT);
                EGL14.eglDestroySurface(display, surface);
                surface = EGL14.EGL_NO_SURFACE;
            }
            end.countDown();
        });
        try {
            if (sent) end.await(500, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {}
        return true;
    }

    @Override public void onSurfaceTextureUpdated(SurfaceTexture t) {}
}
