package fr.vitrixxl.qbix;

import android.app.DownloadManager;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;

/** The NativeActivity, with what Android gives only to Java: a file picked in the system's file explorer, a page over the app, its bars, its dark mode, its updates and its pictures. */
public class QbixActivity extends NativeActivity {
    private static final int PICK = 7, PAGE = 8;
    private static final String APK = "application/vnd.android.package-archive";
    /** The file picked, empty when none was; null while the explorer is open. */
    private static volatile byte[] picked;
    /** What the system's bars and the notch cover of each side of the window (left, top, right, bottom), in pixels. */
    private static volatile int[] bars = new int[4];
    /** Whether nothing stands over the app. */
    private boolean resumed;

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

    private File apk() {
        return new File(getExternalFilesDir(null), "qbix.apk");
    }

    /** The system's download of a build, told by its address: its number, its state, its bytes so far and in all; null when there is none. */
    private long[] found(long build) {
        try (Cursor c = getSystemService(DownloadManager.class).query(new DownloadManager.Query())) {
            int url = c.getColumnIndexOrThrow(DownloadManager.COLUMN_URI);
            String[] names = {DownloadManager.COLUMN_ID, DownloadManager.COLUMN_STATUS, DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR, DownloadManager.COLUMN_TOTAL_SIZE_BYTES};
            while (c.moveToNext()) {
                if (!c.getString(url).endsWith("?" + build)) continue;
                long[] found = new long[names.length];
                for (int i = 0; i < names.length; i++) found[i] = c.getLong(c.getColumnIndexOrThrow(names[i]));
                return found;
            }
            return null;
        }
    }

    /** How much of a build is on the phone, in hundredths: 100 once its file can be installed, -1 when it has to be downloaded. */
    public int downloaded(long build) {
        long[] d = found(build);
        if (d == null || d[1] == DownloadManager.STATUS_FAILED) return -1;
        if (d[1] != DownloadManager.STATUS_SUCCESSFUL) return d[3] > 0 ? (int) Math.min(99, 100 * d[2] / d[3]) : 0;
        // The file may have been deleted since, or be another build's: it says itself what it is.
        PackageInfo file = getPackageManager().getPackageArchiveInfo(apk().getPath(), 0);
        return file != null && file.getLongVersionCode() >= build ? 100 : -1;
    }

    /** Asks the system for a build; what it had of others goes first, which it would keep under other names. */
    public void download(String url, long build) {
        DownloadManager downloads = getSystemService(DownloadManager.class);
        try (Cursor c = downloads.query(new DownloadManager.Query())) {
            while (c.moveToNext()) downloads.remove(c.getLong(c.getColumnIndexOrThrow(DownloadManager.COLUMN_ID)));
        }
        apk().delete();
        downloads.enqueue(new DownloadManager.Request(Uri.parse(url + "?" + build)).setMimeType(APK).setDestinationInExternalFilesDir(this, null, "qbix.apk"));
    }

    /** Shows the system's installer a build downloaded. */
    public void install(long build) {
        Uri file = getSystemService(DownloadManager.class).getUriForDownloadedFile(found(build)[0]);
        startActivity(new Intent(Intent.ACTION_VIEW).setDataAndType(file, APK).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION));
    }

    /** Puts a picture among the phone's own, then shows the system's ways to share it. */
    public boolean keep(String name, byte[] png) {
        ContentValues about = new ContentValues();
        about.put(MediaStore.MediaColumns.DISPLAY_NAME, name);
        about.put(MediaStore.MediaColumns.MIME_TYPE, "image/png");
        about.put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/Qbix");
        Uri picture = getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, about);
        if (picture == null) return false;
        try (OutputStream out = getContentResolver().openOutputStream(picture)) {
            out.write(png);
        } catch (Exception e) {
            getContentResolver().delete(picture, null, null);
            return false;
        }
        Intent send = new Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, picture).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        // The one who chooses reads it too, for its preview.
        send.setClipData(ClipData.newRawUri(null, picture));
        runOnUiThread(() -> startActivity(Intent.createChooser(send, null)));
        return true;
    }

    /** Opens a page over the app with the browser's own engine (a custom tab), a sheet nearly as tall as the screen on the app's ground. */
    public boolean page(String url, int ground) {
        Bundle session = new Bundle();
        // None: the page is asked for alone. A sheet has to be opened for a result.
        session.putBinder("android.support.customtabs.extra.SESSION", null);
        Intent page = new Intent(Intent.ACTION_VIEW, Uri.parse(url)).putExtras(session)
            .putExtra("android.support.customtabs.extra.TOOLBAR_COLOR", ground)
            .putExtra("android.support.customtabs.extra.TITLE_VISIBILITY", 0)
            .putExtra("androidx.browser.customtabs.extra.NAVIGATION_BAR_COLOR", ground)
            .putExtra("androidx.browser.customtabs.extra.COLOR_SCHEME", Color.luminance(ground) < 0.5 ? 2 : 1)
            .putExtra("androidx.browser.customtabs.extra.SHARE_STATE", 2)
            .putExtra("androidx.browser.customtabs.extra.TOOLBAR_CORNER_RADIUS_DP", 16)
            .putExtra("androidx.browser.customtabs.extra.DISABLE_BACKGROUND_INTERACTION", true)
            .putExtra("androidx.browser.customtabs.extra.INITIAL_ACTIVITY_HEIGHT_PX", (int) (getWindow().getDecorView().getHeight() * 0.88));
        try {
            startActivityForResult(page, PAGE);
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    /** Back to the app from the page opened over it, which most often has gone by itself: called for nothing, the app would go black a moment. */
    public void back() {
        runOnUiThread(() -> {
            if (!resumed) finishActivity(PAGE);
            getWindow().getDecorView().postDelayed(() -> {
                if (!resumed) startActivity(new Intent(this, QbixActivity.class).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP));
            }, 600);
        });
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
    }

    @Override
    protected void onPause() {
        super.onPause();
        resumed = false;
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
