package moe.encore.tracker

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.net.VpnService
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import java.io.File
import java.io.IOException
import java.security.SecureRandom
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class TrackerVpnService : VpnService() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var trackerProcess: Process? = null
    private var tunInterface: ParcelFileDescriptor? = null
    private var serverSocket: LocalServerSocket? = null
    private var boundSocket: LocalSocket? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopTracker()
            stopSelf()
            return START_NOT_STICKY
        }
        if (TrackerState.running) return START_NOT_STICKY

        showForegroundNotification()
        val games = findGames()
        if (games.isEmpty()) {
            stopTracker("Wuthering Waves is not installed")
            stopSelf()
            return START_NOT_STICKY
        }

        val session = relaySession()
        TrackerState.start(session)
        try {
            val executable = File(applicationInfo.nativeLibraryDir, "libtracker.so")
            if (!executable.isFile) throw IOException("Tracker native library is missing")
            tunInterface = establishVpn(games)
            startTracker(executable, tunInterface!!, session)
            TrackerState.addLog("Tracking: ${games.joinToString()}")
        } catch (error: Exception) {
            TrackerState.addLog(error.message ?: error.toString())
            stopTracker(error.message ?: "Tracker failed to start")
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun findGames(): List<String> {
        val packages = if (Build.VERSION.SDK_INT >= 33) {
            packageManager.getInstalledPackages(PackageManager.PackageInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            packageManager.getInstalledPackages(0)
        }
        return packages.map { it.packageName }
            .filter { name -> GAME_MARKERS.any { name.contains(it, ignoreCase = true) } }
            .distinct()
            .sorted()
    }

    private fun establishVpn(games: List<String>): ParcelFileDescriptor {
        val builder = Builder()
            .setSession("encore.moe Tracker")
            .setMtu(1500)
            .addAddress("10.111.222.1", 32)
            .addAddress("fd00:111:222::1", 128)
            .addRoute("0.0.0.0", 0)
            .addRoute("::", 0)
            .addDnsServer("1.1.1.1")
        games.forEach { builder.addAllowedApplication(it) }
        return builder.establish() ?: throw IOException("Could not establish the VPN")
    }

    private fun startTracker(executable: File, tun: ParcelFileDescriptor, session: String) {
        val socketFile = File(filesDir, "tun.sock")
        if (socketFile.exists() && !socketFile.delete()) {
            throw IOException("Could not remove the stale tracker socket")
        }

        val localSocket = LocalSocket(LocalSocket.SOCKET_STREAM)
        localSocket.bind(LocalSocketAddress(socketFile.absolutePath, LocalSocketAddress.Namespace.FILESYSTEM))
        boundSocket = localSocket
        serverSocket = LocalServerSocket(localSocket.fileDescriptor)

        thread(name = "tracker-tun-handoff", isDaemon = true) {
            try {
                serverSocket?.accept()?.use { client ->
                    client.setFileDescriptorsForSend(arrayOf(tun.fileDescriptor))
                    client.outputStream.write(1)
                    client.outputStream.flush()
                }
            } catch (error: Exception) {
                if (TrackerState.running) TrackerState.addLog("TUN handoff: ${error.message ?: error}")
            }
        }

        val process = ProcessBuilder(
            executable.absolutePath,
            "-tun-socket", socketFile.absolutePath,
            "-ui=false",
            "-stdin-exit",
            "-relay", RELAY_URL,
            "-relay-session", session
        ).directory(filesDir).redirectErrorStream(true).start()
        trackerProcess = process

        thread(name = "tracker-output", isDaemon = true) {
            try {
                process.inputStream.bufferedReader().useLines { lines ->
                    lines.forEach { TrackerState.addLog(it) }
                }
                TrackerState.addLog("Tracker exited with code ${process.waitFor()}")
            } catch (error: Exception) {
                if (TrackerState.running) TrackerState.addLog("Tracker output: ${error.message ?: error}")
            }
            if (TrackerState.running && trackerProcess === process) {
                mainHandler.post {
                    if (TrackerState.running && trackerProcess === process) {
                        stopTracker("Tracker exited")
                        stopSelf()
                    }
                }
            }
        }
    }

    // The session id is the import page's read secret: 128 bits from the OS RNG.
    private fun relaySession(): String {
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }

    private fun showForegroundNotification() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.notification_channel),
            NotificationManager.IMPORTANCE_LOW
        )
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)

        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE
        )
        val notification = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(getString(R.string.notification_title))
            .setContentText(getString(R.string.notification_text))
            .setContentIntent(openApp)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun stopTracker(message: String? = null) {
        TrackerState.stop(message ?: if (TrackerState.running) "Stopped" else TrackerState.message)
        val process = trackerProcess
        trackerProcess = null
        try {
            process?.outputStream?.close()
        } catch (_: IOException) {
        }
        if (process != null) {
            thread(name = "tracker-shutdown", isDaemon = true) {
                try {
                    if (!process.waitFor(2, TimeUnit.SECONDS)) process.destroy()
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    process.destroy()
                }
            }
        }

        runCatching { serverSocket?.close() }
        runCatching { boundSocket?.close() }
        runCatching { tunInterface?.close() }
        serverSocket = null
        boundSocket = null
        tunInterface = null
        File(filesDir, "tun.sock").delete()
        stopForeground(STOP_FOREGROUND_REMOVE)
    }

    override fun onRevoke() {
        stopTracker("VPN permission revoked")
        stopSelf()
        super.onRevoke()
    }

    override fun onDestroy() {
        stopTracker()
        super.onDestroy()
    }

    companion object {
        const val ACTION_STOP = "moe.encore.tracker.STOP"
        private const val CHANNEL_ID = "tracker"
        private const val NOTIFICATION_ID = 1
        private const val RELAY_URL = "https://api-v2.encore.moe/api/map-relay"
        private val GAME_MARKERS = listOf("kurogame", "wutheringwaves", "mingchao")
    }
}
