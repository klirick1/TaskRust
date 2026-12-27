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
        Class<?> thread = Class.forName("android.app.ActivityThread");
        Object current = thread.getMethod("systemMain").invoke(null);
        Context context = (Context) thread.getMethod("getSystemContext").invoke(current);
        PackageManager pm = context.getPackageManager();
        for (ApplicationInfo app : pm.getInstalledApplications(0)) {
            try {
                String label = pm.getApplicationLabel(app).toString();
                String icon = "";
                try {
                    Drawable drawable = pm.getApplicationIcon(app);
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
            } catch (RuntimeException ignored) {}
        }
    }
}
