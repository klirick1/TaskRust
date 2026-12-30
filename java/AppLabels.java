import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.util.Base64;
import java.io.ByteArrayOutputStream;

public final class AppLabels {
    public static void main(String[] args) throws Exception {
        try {
            collect(args.length > 0 && "--all".equals(args[0]));
        } catch (Throwable e) {
            e.printStackTrace(System.err);
        }
        System.exit(0);
    }
    private static void collect(boolean all) throws Exception {
        android.os.Looper.prepareMainLooper();
        Class<?> thread = Class.forName("android.app.ActivityThread");
        // systemMain() attaches a second system process to ActivityManager.
        // Only create the context needed to access PackageManager.
        Object current = thread.getDeclaredConstructor().newInstance();
        Context context = (Context) thread.getMethod("getSystemContext").invoke(current);
        PackageManager pm = context.getPackageManager();
        for (ApplicationInfo app : pm.getInstalledApplications(0)) {
            if (!all && (app.flags & ApplicationInfo.FLAG_SYSTEM) != 0) continue;
            try {
                android.content.res.AssetManager assets = android.content.res.AssetManager.class.getDeclaredConstructor().newInstance();
                java.lang.reflect.Method add = android.content.res.AssetManager.class.getMethod("addAssetPath", String.class);
                add.invoke(assets, app.sourceDir);
                if (app.splitSourceDirs != null) for (String split : app.splitSourceDirs) add.invoke(assets, split);
                android.content.res.Resources resources = new android.content.res.Resources(assets,
                    context.getResources().getDisplayMetrics(), context.getResources().getConfiguration());
                String label = app.nonLocalizedLabel != null ? app.nonLocalizedLabel.toString() : app.packageName;
                if (app.labelRes != 0) {
                    try { label = resources.getText(app.labelRes).toString(); } catch (RuntimeException ignored) {}
                }
                String icon = "";
                try {
                    Drawable drawable = resources.getDrawable(app.icon, null);
                    Bitmap bitmap = Bitmap.createBitmap(48, 48, Bitmap.Config.ARGB_8888);
                    Canvas canvas = new Canvas(bitmap);
                    drawable.setBounds(0, 0, 48, 48);
                    drawable.draw(canvas);
                    ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                    if (bitmap.compress(Bitmap.CompressFormat.PNG, 100, bytes))
                        icon = Base64.encodeToString(bytes.toByteArray(), Base64.NO_WRAP);
                    bitmap.recycle();
                } catch (RuntimeException ignored) {}
                System.out.println(app.packageName + "\t" + label.replaceAll("[\\r\\n\\t]", " ") + "\t" + icon);
                assets.close();
            } catch (Exception ignored) {}
        }
    }
}
