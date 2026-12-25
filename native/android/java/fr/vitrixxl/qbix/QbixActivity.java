package fr.vitrixxl.qbix;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Bundle;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;

/** The NativeActivity, with what Android gives only to Java: a file picked in the system's file explorer, its bars and its dark mode. */
public class QbixActivity extends NativeActivity {
    private static final int PICK = 7;
    /** The file picked, empty when none was; null while the explorer is open. */
    private static volatile byte[] picked;
    /** What the system's bars and the notch cover of each side of the window (left, top, right, bottom), in pixels. */
    private static volatile int[] bars = new int[4];

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // Without a colour of the app's own, the system draws its buttons for the theme's ground, whatever they are told (icons).
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            // The line of the gestures takes no press (tappableElement): nothing has to keep clear of it.
            Insets in = insets.getInsets(WindowInsets.Type.statusBars() | WindowInsets.Type.tappableElement() | WindowInsets.Type.displayCutout());
            bars = new int[] {in.left, in.top, in.right, in.bottom};
            return view.onApplyWindowInsets(insets);
        });
    }

    /** What the bars cover, then 1 in dark mode. The native side's own configuration stays as the app was opened. */
    public int[] system() {
        int night = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        int[] sides = bars;
        return new int[] {sides[0], sides[1], sides[2], sides[3], night == Configuration.UI_MODE_NIGHT_YES ? 1 : 0};
    }

    /** Whether the icons of the system's bars are dark, at the top of the window and at its foot. */
    public void icons(boolean top, boolean foot) {
        int status = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS, buttons = WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        runOnUiThread(() -> {
            WindowInsetsController bars = getWindow().getInsetsController();
            if (bars != null) bars.setSystemBarsAppearance((top ? status : 0) | (foot ? buttons : 0), status | buttons);
        });
    }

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
