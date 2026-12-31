package app.usewing.wing;

/** 러스트로 만든 엔진. AI와 이야기하고 무엇을 누를지 정한다. */
final class Core {
    static { System.loadLibrary("wing"); }

    static native void start(Host host, android.content.Context app, String dir, String locale);
    static native String view();
    static native String config();
    static native String presets();
    static native void setup(String config);
    static native void send(String op, String arg);
    static native String models(String connection);

    private Core() {}
}
