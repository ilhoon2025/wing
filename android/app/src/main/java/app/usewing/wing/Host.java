package app.usewing.wing;

import android.content.Intent;
import android.net.Uri;

import org.json.JSONObject;

/** 엔진이 부르는 곳. 엔진의 스레드에서 불리고, '!'로 시작하는 답은 사용자와 AI가 읽을 오류다. */
public final class Host {
    private static final String OFF = "!설정 > 접근성에서 Wing을 켜 주세요.";

    public String call(String op, String arg) {
        try {
            App app = App.me;
            switch (op) {
                case "changed": App.changed(); return "";
                case "secret": return app.secrets.get(arg);
                case "keep": { JSONObject o = new JSONObject(arg); app.secrets.put(o.getString("id"), o.getString("value")); return ""; }
                case "speak": app.mouth.say(arg); return "";
                case "listen": return app.ear.open(arg);
                case "unlisten": app.ear.close(); return "";
                case "find": return Apps.find(app, arg);
            }
            WingService s = WingService.me;
            if (s == null) return OFF;
            switch (op) {
                case "size": return s.size();
                case "nodes": return s.nodes(Integer.parseInt(arg));
                case "settle": return s.settle(Long.parseLong(arg));
                case "at": { String[] p = arg.split(" "); return s.at(Integer.parseInt(p[0]), Integer.parseInt(p[1])); }
                case "focused": return s.focused();
                case "front": return s.front();
                case "touch": return s.touch(new JSONObject(arg));
                case "type": return s.type(arg);
                case "key": return s.key(arg);
                case "leave": s.bar.leave(); return "";
                case "dodge": s.bar.dodge(true); return "";
                case "undodge": s.bar.dodge(false); return "";
                case "url": s.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(arg)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); return "";
                case "app": {
                    Intent i = s.getPackageManager().getLaunchIntentForPackage(arg);
                    if (i == null) return "!이 앱은 열 수 없어요";
                    s.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                    return "";
                }
            }
            return "!할 수 없는 일이에요: " + op;
        } catch (Exception e) {
            return "!" + (e.getMessage() == null ? e.toString() : e.getMessage());
        }
    }

    public byte[] shot(int x, int y, int w, int h, int toW, int toH) {
        WingService s = WingService.me;
        return s == null ? null : s.shot(x, y, w, h, toW, toH);
    }
}
