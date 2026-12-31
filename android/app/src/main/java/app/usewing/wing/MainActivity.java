package app.usewing.wing;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.FrameLayout;

/** 앱 화면: 엔진이 그리는 설정 창 하나. */
public final class MainActivity extends Activity {
    static MainActivity me;
    private Pane pane;
    private Hand hand;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        me = this;
        getWindow().setDecorFitsSystemWindows(false);
        pane = new Pane(this, Pane.SETTINGS, (ime, r, g) -> hand.ime(ime));
        hand = new Hand(this, pane);
        FrameLayout root = new FrameLayout(this);
        root.addView(pane);
        root.addView(hand);
        root.setOnApplyWindowInsetsListener((v, i) -> {
            Insets s = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            pane.inset = new Rect(s.left, s.top, s.right, s.bottom);
            Pane.wake(Pane.SETTINGS, 0);
            return WindowInsets.CONSUMED;
        });
        setContentView(root);
        bars();
        asked(getIntent());
    }

    /** 위아래 시스템 글씨가 바탕에 맞게 보이게 한다. */
    private void bars() {
        boolean night = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        getWindow().getInsetsController().setSystemBarsAppearance(night ? 0 : light, light);
    }

    @Override protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        asked(i);
    }

    private void asked(Intent i) {
        if (i.getBooleanExtra("mic", false)) requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, 1);
    }

    @Override protected void onResume() {
        super.onResume();
        Pane.wake(Pane.SETTINGS, 0);
    }

    @Override protected void onDestroy() {
        if (me == this) me = null;
        pane.free();
        super.onDestroy();
    }
}
