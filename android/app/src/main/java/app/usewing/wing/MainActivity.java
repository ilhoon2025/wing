package app.usewing.wing;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.Dialog;
import android.content.Intent;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.provider.Settings;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 앱 화면: 권한 켜기, AI 연결, 대화, 설정. */
public final class MainActivity extends Activity {
    private static final int W = ViewGroup.LayoutParams.WRAP_CONTENT, M = ViewGroup.LayoutParams.MATCH_PARENT;
    private Ui ui;
    private LinearLayout page, talk;
    private EditText input;
    private JSONObject cfg = new JSONObject();
    private String shownLog = "";
    private boolean wasOn;
    private final Runnable watch = this::live;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        ui = new Ui(this);
        getWindow().setDecorFitsSystemWindows(false);
        LinearLayout root = ui.box(true);
        root.setBackgroundColor(ui.back);
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setDefaultFocusHighlightEnabled(false);
        FrameLayout middle = new FrameLayout(this);
        page = ui.box(true);
        page.setPadding(ui.dp(20), ui.dp(12), ui.dp(20), ui.dp(24));
        middle.addView(page, new FrameLayout.LayoutParams(Math.min(getResources().getDisplayMetrics().widthPixels, ui.dp(620)), W, Gravity.CENTER_HORIZONTAL));
        scroll.addView(middle);
        root.addView(scroll, new LinearLayout.LayoutParams(M, 0, 1));
        root.addView(sender(), ui.wide(0));
        root.setOnApplyWindowInsetsListener((v, i) -> {
            Insets s = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            v.setPadding(s.left, s.top, s.right, s.bottom);
            return WindowInsets.CONSUMED;
        });
        setContentView(root);
        asked(getIntent());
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
        App.watchers.add(watch);
        front(true);
        build();
    }

    @Override protected void onPause() {
        App.watchers.remove(watch);
        front(false);
        super.onPause();
    }

    private static void front(boolean on) {
        WingService.home = on;
        if (WingService.me != null && WingService.me.bar != null) WingService.me.bar.home(on);
    }

    private void live() {
        if (wasOn != (WingService.me != null)) build(); else talk();
    }

    private void save() {
        Core.setup(cfg.toString());
        build();
    }

    private void put(String k, Object v) {
        try { cfg.put(k, v); } catch (JSONException e) { throw new IllegalStateException(e); }
        save();
    }

    private static JSONObject obj(String s) {
        try { return new JSONObject(s); } catch (JSONException e) { return new JSONObject(); }
    }

    private static JSONArray arr(String s) {
        try { return new JSONArray(s); } catch (JSONException e) { return new JSONArray(); }
    }

    // ── 화면 ──

    private LinearLayout card(String title, String note) {
        LinearLayout l = ui.box(true);
        l.setBackground(ui.round(ui.card, 26));
        l.setPadding(ui.dp(20), ui.dp(18), ui.dp(20), ui.dp(20));
        TextView t = ui.text(title, 18, ui.ink, true);
        t.setAccessibilityHeading(true);
        l.addView(t);
        if (note != null) l.addView(ui.text(note, 14, ui.dim, false), ui.wide(4));
        page.addView(l, ui.wide(14));
        return l;
    }

    private void build() {
        cfg = obj(Core.config());
        wasOn = WingService.me != null;
        shownLog = "";
        boolean fresh = page.getChildCount() == 0;
        page.removeAllViews();

        LinearLayout head = ui.box(false);
        ImageView logo = new ImageView(this);
        logo.setImageResource(R.drawable.wing);
        logo.setBackground(ui.sunset(15));
        logo.setPadding(ui.dp(9), ui.dp(9), ui.dp(9), ui.dp(9));
        head.addView(logo, new LinearLayout.LayoutParams(ui.dp(44), ui.dp(44)));
        TextView name = ui.text("Wing", 26, ui.ink, true);
        name.setPadding(ui.dp(12), 0, 0, 0);
        head.addView(name);
        page.addView(head);

        if (!wasOn) {
            LinearLayout l = card("화면 조작 켜기", "Wing이 화면을 보고 대신 누르려면 접근성 권한이 필요해요. 시킨 일을 할 때만 화면을 보고, 그 화면은 직접 연결한 AI에게만 보내요.");
            l.addView(ui.button("접근성 설정 열기", true, v -> startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))), ui.wide(14));
            l.addView(ui.text("스위치가 회색이면: 아래 앱 정보에서 오른쪽 위 점 세 개를 누르고 ‘제한된 설정 허용’을 고른 다음 다시 켜 주세요.", 13, ui.dim, false), ui.wide(12));
            l.addView(ui.button("앱 정보 열기", false, v -> startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + getPackageName())))), ui.wide(10));
        }
        connections();
        talk = card("대화", null);
        talk();
        settings();
        if (fresh) for (int i = 0; i < page.getChildCount(); i++) {
            View v = page.getChildAt(i);
            v.setAlpha(0);
            v.setTranslationY(ui.dp(26));
            v.animate().alpha(1).translationY(0).setInterpolator(Ui.OUT).setStartDelay(i * 55L).setDuration(420).start();
        }
    }

    private void connections() {
        JSONArray all = cfg.optJSONArray("connections");
        int n = all == null ? 0 : all.length();
        LinearLayout l = card("AI", n == 0 ? "쓰고 있는 AI를 연결하면 바로 시작할 수 있어요." : null);
        String now = cfg.optString("active");
        boolean found = false;
        for (int i = 0; i < n; i++) found |= all.optJSONObject(i).optString("id").equals(now);
        for (int i = 0; i < n; i++) {
            JSONObject c = all.optJSONObject(i);
            String id = c.optString("id"), model = c.optString("model");
            boolean on = id.equals(now) || !found && i == 0;
            LinearLayout r = ui.box(false);
            r.setBackground(ui.press(ui.round(ui.field, 18), 18));
            r.setPadding(ui.dp(16), ui.dp(6), ui.dp(4), ui.dp(6));
            LinearLayout t = ui.box(true);
            t.addView(ui.text(c.optString("name"), 16, ui.ink, true));
            t.addView(ui.text((on ? "사용 중" : "누르면 바꿔요") + (model.isEmpty() ? "" : " · " + model), 13, on ? ui.ink : ui.dim, false));
            r.addView(t, new LinearLayout.LayoutParams(0, W, 1));
            if (on) {
                View dot = new View(this);
                dot.setBackground(ui.round(Ui.ORANGE, 5));
                r.addView(dot, new LinearLayout.LayoutParams(ui.dp(10), ui.dp(10)));
            }
            r.addView(ui.icon(R.drawable.x, ui.dim, c.optString("name") + " 연결 지우기", v -> remove(id, c.optString("name"))), new LinearLayout.LayoutParams(ui.dp(48), ui.dp(48)));
            r.setSelected(on);
            r.setOnClickListener(v -> put("active", id));
            l.addView(r, ui.wide(10));
        }
        l.addView(ui.button("AI 연결하기", n == 0, v -> choose()), ui.wide(14));
    }

    private void remove(String id, String name) {
        new AlertDialog.Builder(this).setTitle(name + " 연결을 지울까요?").setMessage("저장한 키도 함께 지워요.").setNegativeButton("그대로 두기", null).setPositiveButton("지우기", (d, w) -> {
            JSONArray out = new JSONArray(), all = cfg.optJSONArray("connections");
            for (int i = 0; all != null && i < all.length(); i++) if (!all.optJSONObject(i).optString("id").equals(id)) out.put(all.optJSONObject(i));
            keep(id, "");
            put("connections", out);
        }).show();
    }

    private void keep(String id, String key) {
        try { App.me.secrets.put(id, key); } catch (Exception e) { say("키를 저장하지 못했어요"); }
    }

    private void say(String s) { Toast.makeText(this, s, Toast.LENGTH_LONG).show(); }

    // ── AI 연결 ──

    private LinearLayout sheet(Dialog d, String title) {
        LinearLayout l = ui.box(true);
        l.setPadding(ui.dp(22), ui.dp(22), ui.dp(22), ui.dp(24));
        l.addView(ui.text(title, 20, ui.ink, true));
        ScrollView s = new ScrollView(this);
        s.setBackground(ui.round(ui.card, 28));
        s.addView(l);
        d.requestWindowFeature(android.view.Window.FEATURE_NO_TITLE);
        d.setContentView(s);
        android.view.Window w = d.getWindow();
        w.setBackgroundDrawable(new android.graphics.drawable.InsetDrawable(ui.round(0, 0), ui.dp(12)));
        w.setLayout(M, W);
        w.setGravity(Gravity.BOTTOM);
        w.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        s.setTranslationY(ui.dp(60));
        s.animate().translationY(0).setInterpolator(Ui.SPRING).setDuration(380).start();
        return l;
    }

    private void choose() {
        Dialog d = new Dialog(this);
        LinearLayout l = sheet(d, "어떤 AI를 쓸까요?");
        JSONArray all = arr(Core.presets());
        for (int i = 0; i < all.length(); i++) {
            JSONObject p = all.optJSONObject(i);
            LinearLayout r = ui.box(true);
            r.setBackground(ui.press(ui.round(ui.field, 18), 18));
            r.setPadding(ui.dp(16), ui.dp(11), ui.dp(16), ui.dp(11));
            r.addView(ui.text(p.optString("name"), 16, ui.ink, true));
            r.addView(ui.text(p.optString("note"), 13, ui.dim, false));
            r.setOnClickListener(v -> { d.dismiss(); connect(p); });
            l.addView(r, ui.wide(i == 0 ? 16 : 8));
        }
        d.show();
    }

    private EditText field(LinearLayout l, String label, String value, int type) {
        TextView t = ui.text(label, 13, ui.dim, true);
        l.addView(t, ui.wide(14));
        EditText e = new EditText(this);
        e.setId(View.generateViewId());
        t.setLabelFor(e.getId());
        e.setText(value);
        e.setTextSize(16);
        e.setTextColor(ui.ink);
        e.setInputType(type);
        e.setBackground(ui.round(ui.field, 16));
        e.setPadding(ui.dp(16), ui.dp(13), ui.dp(16), ui.dp(13));
        l.addView(e, ui.wide(6));
        return e;
    }

    private void connect(JSONObject p) {
        Dialog d = new Dialog(this);
        LinearLayout l = sheet(d, p.optString("name"));
        boolean custom = p.optString("base").isEmpty();
        int plain = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        EditText base = custom ? field(l, "주소 (…/v1)", "http://", plain | InputType.TYPE_TEXT_VARIATION_URI) : null;
        EditText key = field(l, custom ? "API 키 (없으면 비워 두세요)" : "API 키", "", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        EditText model = field(l, "모델", p.optString("model"), plain);
        String id = p.optString("id");
        TextView note = ui.text("키는 이 휴대폰 안에 잠가서 보관해요.", 13, ui.dim, false);
        l.addView(note, ui.wide(12));

        java.util.function.Supplier<JSONObject> made = () -> {
            try {
                return new JSONObject().put("id", id).put("name", p.optString("name")).put("kind", p.optString("kind")).put("base", custom ? base.getText().toString().trim() : p.optString("base")).put("model", model.getText().toString().trim());
            } catch (JSONException e) { throw new IllegalStateException(e); }
        };
        boolean[] done = {false};
        l.addView(ui.button("모델 고르기", false, v -> {
            keep(id, key.getText().toString().trim());
            note.setText("모델을 불러오는 중");
            String c = made.get().toString();
            new Thread(() -> {
                String r = Core.models(c);
                runOnUiThread(() -> {
                    if (!d.isShowing()) return;
                    JSONArray a = arr(r);
                    note.setText(r.startsWith("!") ? r.substring(1) : a.length() == 0 ? "모델 목록이 비어 있어요. 이름을 직접 써 주세요." : "모델 " + a.length() + "개를 찾았어요.");
                    if (a.length() == 0) return;
                    String[] names = new String[a.length()];
                    for (int i = 0; i < names.length; i++) names[i] = a.optString(i);
                    new AlertDialog.Builder(this).setTitle("모델 고르기").setItems(names, (x, i) -> model.setText(names[i])).show();
                });
            }).start();
        }), ui.wide(14));
        l.addView(ui.button("연결하기", true, v -> {
            JSONObject c = made.get();
            if (!custom && key.length() == 0) { note.setText("API 키를 넣어 주세요."); return; }
            if (custom && !c.optString("base").matches("(https?|wss?)://.+")) { note.setText("주소는 http:// 나 https:// 로 시작해야 해요."); return; }
            if (c.optString("model").isEmpty()) { note.setText("모델을 골라 주세요."); return; }
            keep(id, key.getText().toString().trim());
            done[0] = true;
            try {
                JSONArray all = cfg.optJSONArray("connections");
                cfg.put("connections", (all == null ? new JSONArray() : all).put(c)).put("active", id);
            } catch (JSONException e) { throw new IllegalStateException(e); }
            d.dismiss();
            save();
        }), ui.wide(8));
        d.setOnDismissListener(x -> { if (!done[0]) keep(id, ""); });
        d.show();
    }

    // ── 대화 ──

    private View sender() {
        LinearLayout r = ui.box(false);
        r.setPadding(ui.dp(16), ui.dp(8), ui.dp(16), ui.dp(12));
        input = new EditText(this);
        input.setHint("무엇을 할까요?");
        input.setTextSize(16);
        input.setTextColor(ui.ink);
        input.setHintTextColor(ui.dim);
        input.setMaxLines(4);
        input.setBackground(ui.round(ui.card, 26));
        input.setPadding(ui.dp(20), ui.dp(13), ui.dp(20), ui.dp(13));
        input.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        r.addView(input, new LinearLayout.LayoutParams(0, W, 1));
        ImageView go = ui.icon(R.drawable.up, 0xFFFFFFFF, "보내기", v -> {
            String t = input.getText().toString().trim();
            if (t.isEmpty()) return;
            input.setText("");
            Core.send("say", t);
            // 이 앱이 가리고 있으면 AI가 볼 화면이 없다
            if (WingService.me != null) moveTaskToBack(true);
        });
        go.setBackground(ui.press(ui.round(Ui.DEEP, 24), 24));
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(ui.dp(48), ui.dp(48));
        p.leftMargin = ui.dp(8);
        r.addView(go, p);
        return r;
    }

    private void talk() {
        JSONArray log = obj(Core.view()).optJSONArray("log");
        String now = String.valueOf(log);
        if (talk == null || now.equals(shownLog)) return;
        shownLog = now;
        while (talk.getChildCount() > 1) talk.removeViewAt(1);
        int n = log == null ? 0 : log.length();
        if (n == 0) {
            talk.addView(ui.text("아래에 적거나, 화면 옆의 동그란 날개를 눌러 말해 보세요. 예: 유튜브에서 비 오는 소리 틀어 줘", 14, ui.dim, false), ui.wide(4));
            return;
        }
        for (int i = Math.max(0, n - 30); i < n; i++) {
            JSONArray e = log.optJSONArray(i);
            String who = e.optString(0);
            boolean me = who.equals("me");
            TextView t = ui.text(e.optString(1), 15, who.equals("error") ? Ui.ORANGE : ui.ink, false);
            t.setTextIsSelectable(true);
            LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(me ? W : M, W);
            p.topMargin = ui.dp(10);
            if (me) {
                t.setBackground(ui.round(ui.field, 18));
                t.setPadding(ui.dp(14), ui.dp(9), ui.dp(14), ui.dp(9));
                p.gravity = Gravity.END;
            }
            talk.addView(t, p);
        }
        talk.addView(ui.button("새 대화", false, v -> Core.send("reset", "")), ui.wide(16));
    }

    // ── 설정 ──

    private void pick(LinearLayout l, String label, String key, String[][] options, java.util.function.Consumer<String> set) {
        l.addView(ui.text(label, 14, ui.dim, true), ui.wide(16));
        LinearLayout r = ui.box(false);
        r.setBackground(ui.round(ui.field, 20));
        r.setPadding(ui.dp(4), ui.dp(4), ui.dp(4), ui.dp(4));
        for (String[] o : options) {
            boolean on = cfg.optString(key).equals(o[0]);
            TextView t = ui.text(o[1], 14, on ? 0xFFFFFFFF : ui.ink, on);
            t.setGravity(Gravity.CENTER);
            t.setMinHeight(ui.dp(44));
            t.setBackground(ui.press(on ? ui.round(Ui.DEEP, 17) : null, 17));
            t.setSelected(on);
            t.setOnClickListener(v -> set.accept(o[0]));
            Ui.bounce(t);
            r.addView(t, new LinearLayout.LayoutParams(0, W, 1));
        }
        l.addView(r, ui.wide(6));
    }

    private void settings() {
        LinearLayout l = card("설정", null);
        pick(l, "속도", "speed", new String[][]{{"Careful", "천천히"}, {"Balanced", "보통"}, {"Fast", "빠르게"}}, v -> put("speed", v));
        pick(l, "묻기", "ask", new String[][]{{"Always", "항상"}, {"Risky", "중요할 때"}, {"Never", "전체 허용"}}, v -> {
            if (!v.equals("Never")) { put("ask", v); return; }
            new AlertDialog.Builder(this).setTitle("묻지 않고 모두 할까요?").setMessage("보내기, 지우기, 결제까지 확인 없이 해요. 화면을 만지면 언제든 멈춰요.").setNegativeButton("취소", null).setPositiveButton("전체 허용", (d, w) -> put("ask", v)).show();
        });
        pick(l, "말하기 언어", "voice_lang", new String[][]{{"", "자동"}, {"ko", "한국어"}, {"en", "영어"}, {"ja", "일본어"}, {"zh", "중국어"}}, v -> put("voice_lang", v));
        String on = String.valueOf(cfg.optBoolean("speak"));
        l.addView(ui.text("대답 읽어 주기", 14, ui.dim, true), ui.wide(16));
        LinearLayout r = ui.box(false);
        r.addView(ui.text("AI의 대답을 소리로 들어요", 15, ui.ink, false), new LinearLayout.LayoutParams(0, W, 1));
        android.widget.Switch s = new android.widget.Switch(this);
        s.setContentDescription("대답 읽어 주기");
        s.setMinHeight(ui.dp(48));
        s.setChecked(on.equals("true"));
        s.setOnCheckedChangeListener((v, c) -> put("speak", c));
        r.addView(s);
        l.addView(r, ui.wide(0));
        l.addView(ui.text("늘 지킬 것", 14, ui.dim, true), ui.wide(12));
        String rules = cfg.optString("instructions");
        TextView t = ui.text(rules.isEmpty() ? "예: 존댓말로 답해 줘" : rules, 15, rules.isEmpty() ? ui.dim : ui.ink, false);
        t.setBackground(ui.press(ui.round(ui.field, 16), 16));
        t.setPadding(ui.dp(16), ui.dp(13), ui.dp(16), ui.dp(13));
        t.setOnClickListener(v -> rules(rules));
        l.addView(t, ui.wide(6));
        JSONArray m = cfg.optJSONArray("memory");
        if (m != null && m.length() > 0) l.addView(ui.button("기억한 것 " + m.length() + "개 지우기", false, v -> put("memory", new JSONArray())), ui.wide(14));
    }

    private void rules(String now) {
        Dialog d = new Dialog(this);
        LinearLayout l = sheet(d, "늘 지킬 것");
        EditText e = field(l, "AI가 일할 때마다 지켜요", now, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        e.setMinLines(3);
        e.setGravity(Gravity.TOP);
        l.addView(ui.button("저장하기", true, v -> { d.dismiss(); put("instructions", e.getText().toString().trim()); }), ui.wide(14));
        d.show();
    }
}
