package app.usewing.wing;

import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/** 보이지 않는 손: 터치와 자판을 그림판에 넘긴다. */
class Hand extends View {
    private final Pane pane;
    private int ime;
    /** 이번에 쓴 글과 쓰는 중인 글. 자판이 앞 글을 물어볼 때 쓴다 */
    private final StringBuilder done = new StringBuilder();
    private String making = "";

    Hand(Context c, Pane pane) {
        super(c);
        this.pane = pane;
        setFocusable(true);
        setFocusableInTouchMode(true);
        setDefaultFocusHighlightEnabled(false);
    }

    /** 0이면 자판을 내리고, 아니면 그 종류로 올린다. */
    void ime(int kind) {
        if (kind == ime) return;
        boolean up = ime == 0;
        ime = kind;
        done.setLength(0);
        making = "";
        InputMethodManager m = getContext().getSystemService(InputMethodManager.class);
        if (kind == 0) { m.hideSoftInputFromWindow(getWindowToken(), 0); return; }
        requestFocus();
        if (up) postDelayed(this::raise, 60); else m.restartInput(this);
    }

    private void raise() {
        if (ime == 0) return;
        InputMethodManager m = getContext().getSystemService(InputMethodManager.class);
        m.restartInput(this);
        m.showSoftInput(this, 0);
    }

    @Override public boolean onTouchEvent(MotionEvent e) {
        float x = e.getRawX() - pane.x, y = e.getRawY() - pane.y;
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN: pane.touch(0, x, y); return true;
            case MotionEvent.ACTION_MOVE: pane.touch(1, x, y); return true;
            case MotionEvent.ACTION_UP:
                pane.touch(2, x, y);
                // 자판만 내려 둔 칸을 다시 누르면 올린다
                if (ime != 0) postDelayed(this::raise, 80);
                return true;
            case MotionEvent.ACTION_CANCEL: pane.touch(3, x, y); return true;
        }
        return false;
    }

    @Override public boolean onCheckIsTextEditor() { return ime != 0; }

    @Override public InputConnection onCreateInputConnection(EditorInfo i) {
        if (ime == 0) return null;
        i.inputType = InputType.TYPE_CLASS_TEXT | (ime == 2 ? InputType.TYPE_TEXT_VARIATION_PASSWORD : ime == 3 ? InputType.TYPE_TEXT_FLAG_MULTI_LINE : 0);
        i.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN | (ime == 3 ? EditorInfo.IME_FLAG_NO_ENTER_ACTION : EditorInfo.IME_ACTION_SEND);
        i.initialSelStart = i.initialSelEnd = done.length();
        return new BaseInputConnection(this, false) {
            @Override public boolean commitText(CharSequence c, int n) {
                making = "";
                String s = c.toString();
                if (s.equals("\n")) { pane.text(1, "", 0, 0); pane.text(3, "", 0, 0); return true; }
                done.append(s);
                pane.text(1, s, 0, 0);
                return true;
            }
            @Override public boolean setComposingText(CharSequence c, int n) {
                making = c.toString();
                pane.text(0, making, 0, 0);
                return true;
            }
            @Override public boolean finishComposingText() {
                if (making.isEmpty()) return true;
                return commitText(making, 1);
            }
            @Override public boolean setComposingRegion(int a, int b) { return false; }
            @Override public boolean deleteSurroundingText(int before, int after) {
                int n = Math.min(before, done.length());
                done.setLength(done.length() - n);
                pane.text(2, "", before, after);
                return true;
            }
            @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) { return deleteSurroundingText(before, after); }
            @Override public CharSequence getTextBeforeCursor(int n, int f) {
                String s = done + making;
                return s.substring(Math.max(0, s.length() - n));
            }
            @Override public CharSequence getTextAfterCursor(int n, int f) { return ""; }
            @Override public CharSequence getSelectedText(int f) { return null; }
            @Override public boolean performEditorAction(int a) { finishComposingText(); done.setLength(0); pane.text(3, "", 0, 0); return true; }
            @Override public boolean sendKeyEvent(KeyEvent e) { return e.getAction() != KeyEvent.ACTION_DOWN || key(e) || true; }
        };
    }

    private boolean key(KeyEvent e) {
        switch (e.getKeyCode()) {
            case KeyEvent.KEYCODE_DEL:
                if (done.length() > 0) done.setLength(done.length() - 1);
                pane.text(4, "", 0, 0);
                return true;
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER: pane.text(3, "", 0, 0); return true;
        }
        int c = e.getUnicodeChar();
        if (c < 32) return false;
        pane.text(1, new String(Character.toChars(c)), 0, 0);
        return true;
    }

    /** 붙여 쓴 진짜 자판 */
    @Override public boolean onKeyDown(int code, KeyEvent e) { return ime != 0 && key(e) || super.onKeyDown(code, e); }
}
