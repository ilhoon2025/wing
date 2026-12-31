package app.usewing.wing;

import android.content.Context;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;

/** 글을 소리로. 읽는 동안은 자기 목소리를 받아쓰지 않게 귀를 닫는다. */
final class Mouth {
    private final Context app;
    private TextToSpeech tts;
    private boolean ready;
    private String next = "";
    volatile boolean busy;

    Mouth(Context c) { app = c; }

    void say(String t) {
        App.main.post(() -> {
            next = t;
            if (tts == null) {
                if (t.isEmpty()) return;
                tts = new TextToSpeech(app, s -> { ready = s == TextToSpeech.SUCCESS; go(); });
                tts.setOnUtteranceProgressListener(new UtteranceProgressListener() {
                    @Override public void onStart(String id) {}
                    @Override public void onDone(String id) { done(); }
                    @Override public void onError(String id) { done(); }
                });
            } else go();
        });
    }

    private void go() {
        if (!ready) return;
        tts.stop();
        if (next.isEmpty()) { done(); return; }
        busy = tts.speak(next, TextToSpeech.QUEUE_FLUSH, null, "w") == TextToSpeech.SUCCESS;
        if (busy) App.me.ear.again();
    }

    private void done() {
        App.main.post(() -> { if (busy) { busy = false; App.me.ear.again(); } });
    }
}
