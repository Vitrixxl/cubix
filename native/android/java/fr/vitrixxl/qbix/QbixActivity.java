package fr.vitrixxl.qbix;

import android.app.NativeActivity;
import android.content.Intent;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;

/** The NativeActivity, with what Android gives only to Java: a file picked in the system's file explorer. */
public class QbixActivity extends NativeActivity {
    private static final int PICK = 7;
    /** The file picked, empty when none was; null while the explorer is open. */
    private static volatile byte[] picked;

    /** Opens the explorer; the app then asks take() until it answers. */
    public void pick() {
        picked = null;
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            try {
                startActivityForResult(intent, PICK);
            } catch (Exception e) {
                picked = new byte[0];
            }
        });
    }

    public static byte[] take() {
        byte[] b = picked;
        picked = null;
        return b;
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK) return;
        byte[] bytes = new byte[0];
        if (result == RESULT_OK && data != null && data.getData() != null) {
            try (InputStream in = getContentResolver().openInputStream(data.getData())) {
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                byte[] chunk = new byte[65536];
                for (int n; (n = in.read(chunk)) > 0; ) out.write(chunk, 0, n);
                bytes = out.toByteArray();
            } catch (Exception e) {
                bytes = new byte[0];
            }
        }
        picked = bytes;
    }
}
