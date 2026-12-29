import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.app.usage.StorageStatsManager;
import android.os.Process;

public final class RemoteCache {
    public static void main(String[] args) {
        try {
            android.os.Looper.prepareMainLooper();
            Class<?> thread = Class.forName("android.app.ActivityThread");
            Object current = thread.getDeclaredConstructor().newInstance();
            Context system = (Context) thread.getMethod("getSystemContext").invoke(current);
            Context context = system.createPackageContext("com.android.shell", 0);
            StorageStatsManager stats = context.getSystemService(StorageStatsManager.class);
            for (ApplicationInfo app : context.getPackageManager().getInstalledApplications(0)) {
                try {
                    long size = stats.queryStatsForPackage(app.storageUuid, app.packageName,
                            Process.myUserHandle()).getCacheBytes();
                    System.out.println(app.packageName + "\t" + size);
                } catch (Exception e) {
                    System.err.println("Cache unavailable: " + app.packageName);
                }
            }
        } catch (Throwable e) {
            e.printStackTrace(System.err);
            System.exit(1);
        }
        System.exit(0);
    }
}
