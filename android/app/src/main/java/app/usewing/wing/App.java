package app.usewing.wing;

import android.app.Application;
import android.os.Handler;
import android.os.Looper;

import java.util.Locale;
import java.util.concurrent.CopyOnWriteArrayList;

public final class App extends Application {
    static App me;
    static final Handler main = new Handler(Looper.getMainLooper());
    /** 엔진의 상태가 바뀌면 다시 그릴 것들 */
    static final CopyOnWriteArrayList<Runnable> watchers = new CopyOnWriteArrayList<>();
    private static final Runnable tell = () -> { for (Runnable r : watchers) r.run(); };

    Secrets secrets;
    Ear ear;
    Mouth mouth;

    @Override public void onCreate() {
        super.onCreate();
        me = this;
        secrets = new Secrets(this);
        ear = new Ear(this);
        mouth = new Mouth(this);
        Core.start(new Host(), this, getFilesDir().getAbsolutePath(), Locale.getDefault().getLanguage());
    }

    static void changed() {
        main.removeCallbacks(tell);
        main.post(tell);
    }
}
