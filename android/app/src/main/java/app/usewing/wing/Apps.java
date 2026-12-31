package app.usewing.wing;

import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;

import org.json.JSONObject;

/** 이름으로 앱 찾기. */
final class Apps {
    private static String plain(String s) { return s.toLowerCase().replaceAll("[\\s_-]", ""); }

    static String find(Context c, String name) throws Exception {
        PackageManager pm = c.getPackageManager();
        String want = plain(name);
        // 사람들이 흔히 부르는 이름
        String[][] also = {{"설정", "settings"}, {"크롬", "chrome"}, {"유튜브", "youtube"}, {"카톡", "카카오톡"}, {"카메라", "camera"}, {"전화", "phone"}, {"메시지", "messages"}, {"문자", "메시지"}, {"지도", "maps"}, {"사진", "photos"}, {"갤러리", "gallery"}, {"시계", "clock"}, {"계산기", "calculator"}, {"연락처", "contacts"}, {"달력", "calendar"}, {"캘린더", "calendar"}, {"파일", "files"}, {"플레이스토어", "playstore"}};
        ResolveInfo best = null;
        int top = Integer.MAX_VALUE;
        for (ResolveInfo r : pm.queryIntentActivities(new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)) {
            String have = plain(r.loadLabel(pm).toString());
            int n = score(have, want);
            for (String[] a : also) {
                if (want.equals(a[0])) n = Math.min(n, score(have, a[1]) + 1);
                if (want.equals(a[1])) n = Math.min(n, score(have, a[0]) + 1);
            }
            if (n < top) { top = n; best = r; }
        }
        if (best == null || top >= 100000) return "";
        return new JSONObject().put("id", best.activityInfo.packageName).put("name", best.loadLabel(pm).toString()).toString();
    }

    private static int score(String have, String want) {
        if (have.equals(want)) return 0;
        if (want.isEmpty() || have.isEmpty()) return 100000;
        if (have.startsWith(want)) return 10 + have.length();
        if (have.contains(want)) return 1000 + have.length();
        return 100000;
    }

    private Apps() {}
}
