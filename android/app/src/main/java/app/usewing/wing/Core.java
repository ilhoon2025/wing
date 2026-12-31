package app.usewing.wing;

/** 러스트로 만든 엔진. AI와 이야기하고 무엇을 누를지 정하며, 컴퓨터와 같은 코드로 화면을 그린다. */
final class Core {
    static { System.loadLibrary("wing"); }

    static final int BUSY = 1, MARKS = 2;

    static native void start(Host host, android.content.Context app, String dir, String locale);
    static native int state();
    static native void power(boolean on);
    static native void send(String op, String arg);

    // 아래는 모두 그 그림판의 GL 스레드에서만 부른다
    static native long paneNew(int kind);
    static native void paneFree(long pane);
    static native void paneAgain(long pane, boolean on);
    static native void paneFrame(long pane, float[] at, float[] out);
    static native void paneTouch(long pane, int what, float x, float y);
    static native void paneText(long pane, int what, String text, int before, int after);

    private Core() {}
}
