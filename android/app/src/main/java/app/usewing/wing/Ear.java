package app.usewing.wing;

import android.Manifest;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;

import java.util.ArrayList;

/** 말을 글로. 켜 둔 동안 한 마디가 끝나면 바로 다시 듣는다. */
final class Ear implements RecognitionListener {
    private final Context app;
    private SpeechRecognizer now;
    private String lang = "";
    private boolean on;
    private int bad;

    Ear(Context c) { app = c; }

    String open(String l) {
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            App.main.post(() -> app.startActivity(new Intent(app, MainActivity.class).putExtra("mic", true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)));
            return "!마이크를 쓰게 허용한 다음 다시 눌러 주세요.";
        }
        if (!SpeechRecognizer.isRecognitionAvailable(app)) return "!이 휴대폰에는 받아쓰기 기능이 없어요. 구글 앱을 켜거나 설치해 주세요.";
        lang = l;
        App.main.post(() -> { on = true; bad = 0; again(); });
        return "";
    }

    void close() {
        App.main.post(() -> { on = false; drop(); });
    }

    private void drop() {
        if (now != null) { now.destroy(); now = null; }
    }

    void again() {
        drop();
        if (!on || App.me.mouth.busy) return;
        boolean here = Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(app) && bad == 0;
        now = here ? SpeechRecognizer.createOnDeviceSpeechRecognizer(app) : SpeechRecognizer.createSpeechRecognizer(app);
        now.setRecognitionListener(this);
        Intent i = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM).putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true);
        String tag = switch (lang) { case "ko" -> "ko-KR"; case "en" -> "en-US"; case "ja" -> "ja-JP"; case "zh" -> "zh-CN"; default -> ""; };
        if (!tag.isEmpty()) i.putExtra(RecognizerIntent.EXTRA_LANGUAGE, tag);
        now.startListening(i);
    }

    private static String first(Bundle b) {
        ArrayList<String> l = b.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
        return l == null || l.isEmpty() ? "" : l.get(0).trim();
    }

    @Override public void onReadyForSpeech(Bundle b) { Core.send("ready", ""); }
    @Override public void onRmsChanged(float db) { Core.send("level", String.valueOf(Math.max(0f, Math.min(1f, (db - 1f) / 90f)))); }
    @Override public void onPartialResults(Bundle b) { String t = first(b); if (!t.isEmpty()) Core.send("part", t); }

    @Override public void onResults(Bundle b) {
        bad = 0;
        String t = first(b);
        if (!t.isEmpty()) Core.send("heard", t);
        App.main.post(this::again);
    }

    @Override public void onError(int e) {
        if (!on) return;
        if (e == SpeechRecognizer.ERROR_NO_MATCH || e == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) { App.main.postDelayed(this::again, 150); return; }
        // 기기 안 받아쓰기에 언어가 없으면 다음에는 온라인 받아쓰기를 쓴다
        if (++bad <= 3) { App.main.postDelayed(this::again, 400L * bad); return; }
        Core.send("deaf", e == SpeechRecognizer.ERROR_NETWORK || e == SpeechRecognizer.ERROR_NETWORK_TIMEOUT ? "받아쓰기에 인터넷이 필요해요." : e == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ? "마이크를 쓰게 허용해 주세요." : "받아쓰기를 켜지 못했어요 (" + e + ").");
    }

    @Override public void onBeginningOfSpeech() {}
    @Override public void onBufferReceived(byte[] b) {}
    @Override public void onEndOfSpeech() {}
    @Override public void onEvent(int t, Bundle b) {}
}
