package app.usewing.wing;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.nio.charset.StandardCharsets;
import java.security.KeyStore;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** API 키. 휴대폰 밖으로 꺼낼 수 없는 열쇠로 잠가 둔다. */
final class Secrets {
    private final SharedPreferences box;

    Secrets(Context c) { box = c.getSharedPreferences("secrets", Context.MODE_PRIVATE); }

    private static SecretKey lock() throws Exception {
        KeyStore s = KeyStore.getInstance("AndroidKeyStore");
        s.load(null);
        SecretKey k = (SecretKey) s.getKey("wing", null);
        if (k != null) return k;
        KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        g.init(new KeyGenParameterSpec.Builder("wing", KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT).setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        return g.generateKey();
    }

    synchronized String get(String id) {
        try {
            String[] p = box.getString(id, "").split(":");
            if (p.length != 2) return "";
            Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
            c.init(Cipher.DECRYPT_MODE, lock(), new GCMParameterSpec(128, Base64.decode(p[0], Base64.NO_WRAP)));
            return new String(c.doFinal(Base64.decode(p[1], Base64.NO_WRAP)), StandardCharsets.UTF_8);
        } catch (Exception e) {
            return "";
        }
    }

    synchronized void put(String id, String value) throws Exception {
        if (value.isEmpty()) { box.edit().remove(id).apply(); return; }
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE, lock());
        byte[] out = c.doFinal(value.getBytes(StandardCharsets.UTF_8));
        box.edit().putString(id, Base64.encodeToString(c.getIV(), Base64.NO_WRAP) + ":" + Base64.encodeToString(out, Base64.NO_WRAP)).apply();
    }
}
