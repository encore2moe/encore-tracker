package moe.encore.tracker

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.View
import android.widget.Button
import android.widget.TextView
import android.widget.Toast
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

class MainActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private val pollExecutor = Executors.newSingleThreadExecutor()
    private lateinit var toggleButton: Button
    private lateinit var importButton: Button
    private lateinit var liveMapButton: Button
    private lateinit var updateButton: Button
    private lateinit var statusText: TextView
    private lateinit var trafficHint: TextView
    private lateinit var logToggle: Button
    private lateinit var logText: TextView
    private var logVisible = false
    private var pollInFlight = false
    private var statusSession: String? = null
    private var lastStatus: RelayStatus? = null
    private val version by lazy { packageManager.getPackageInfo(packageName, 0).versionName.orEmpty() }

    private data class RelayStatus(val packets: Long, val text: String)

    private val refresh = object : Runnable {
        override fun run() {
            render()
            handler.postDelayed(this, 1000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        toggleButton = findViewById(R.id.toggle_button)
        importButton = findViewById(R.id.import_button)
        liveMapButton = findViewById(R.id.live_map_button)
        updateButton = findViewById(R.id.update_button)
        statusText = findViewById(R.id.status_text)
        trafficHint = findViewById(R.id.traffic_hint)
        logToggle = findViewById(R.id.log_toggle)
        logText = findViewById(R.id.log_text)

        toggleButton.setOnClickListener {
            if (TrackerState.running) stopTracker() else requestStart()
        }
        logToggle.setOnClickListener {
            logVisible = !logVisible
            logText.visibility = if (logVisible) View.VISIBLE else View.GONE
            renderLogs()
        }
        importButton.setOnClickListener { openSite { session -> "player/import/$session?trackerVersion=$version" } }
        liveMapButton.setOnClickListener { openSite { session -> "map?tracker=$session" } }
        updateButton.setOnClickListener { openUrl(RELEASES) }
    }

    private fun openSite(path: (String) -> String) {
        val session = TrackerState.session ?: return
        openUrl("https://encore.moe/${path(session)}")
    }

    private fun openUrl(url: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, "No browser is installed", Toast.LENGTH_SHORT).show()
        }
    }

    override fun onStart() {
        super.onStart()
        pollExecutor.execute {
            val latest = fetchText("$UPDATE_API?version=$version")?.trim()?.takeIf { RELEASE_VERSION.matches(it) }
            handler.post {
                if (!isDestroyed) {
                    updateButton.visibility = if (latest == null) View.GONE else View.VISIBLE
                    if (latest != null) updateButton.text = getString(R.string.update_available, latest)
                }
            }
        }
        handler.post(refresh)
    }

    override fun onStop() {
        handler.removeCallbacks(refresh)
        super.onStop()
    }

    override fun onDestroy() {
        handler.removeCallbacks(refresh)
        pollExecutor.shutdownNow()
        super.onDestroy()
    }

    private fun requestStart() {
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_NOTIFICATIONS)
            return
        }
        requestVpnConsent()
    }

    private fun requestVpnConsent() {
        val consent = VpnService.prepare(this)
        if (consent == null) startTracker() else startActivityForResult(consent, REQUEST_VPN)
    }

    private fun startTracker() {
        startForegroundService(Intent(this, TrackerVpnService::class.java))
    }

    private fun stopTracker() {
        startService(Intent(this, TrackerVpnService::class.java).setAction(TrackerVpnService.ACTION_STOP))
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQUEST_NOTIFICATIONS) requestVpnConsent()
    }

    @Deprecated("VpnService consent uses the platform activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQUEST_VPN) {
            if (resultCode == RESULT_OK) startTracker() else TrackerState.stop("VPN permission is required")
        }
    }

    private fun render() {
        val running = TrackerState.running
        val session = TrackerState.session
        toggleButton.text = if (running) "Stop" else "Start"
        importButton.isEnabled = session != null
        liveMapButton.isEnabled = session != null
        if (!running) {
            statusText.text = TrackerState.message
            trafficHint.visibility = View.GONE
            statusSession = null
            lastStatus = null
        } else {
            if (statusSession != session) {
                statusSession = session
                lastStatus = null
            }
            renderStatus()
        }
        if (running && session != null && !pollInFlight) {
            pollInFlight = true
            pollExecutor.execute {
                val status = fetchStatus(session)
                handler.post {
                    pollInFlight = false
                    if (!isDestroyed && TrackerState.running && TrackerState.session == session) {
                        if (status != null) lastStatus = status
                        renderStatus()
                    }
                }
            }
        }
        renderLogs()
    }

    private fun renderStatus() {
        val status = lastStatus
        statusText.text = when {
            status == null -> "Connecting…"
            status.packets == 0L -> "Log in to the game"
            else -> status.text
        }
        val noTraffic = SystemClock.elapsedRealtime() - TrackerState.startedAt >= 60_000 &&
            (status?.packets ?: 0L) == 0L
        trafficHint.visibility = if (noTraffic) View.VISIBLE else View.GONE
    }

    private fun renderLogs() {
        val logs = TrackerState.logSnapshot()
        logToggle.text = if (logVisible) "Log (${logs.size}) ▾" else "Log (${logs.size}) ▸"
        if (logVisible) logText.text = if (logs.isEmpty()) "No tracker output yet" else logs.joinToString("\n")
    }

    private fun fetchText(url: String): String? {
        val connection = try {
            URL(url).openConnection() as HttpURLConnection
        } catch (_: Exception) {
            return null
        }
        return try {
            connection.connectTimeout = 3000
            connection.readTimeout = 3000
            connection.useCaches = false
            if (connection.responseCode !in 200..299) return null
            connection.inputStream.bufferedReader().use { it.readText() }
        } catch (_: Exception) {
            null
        } finally {
            connection.disconnect()
        }
    }

    private fun fetchStatus(session: String): RelayStatus? {
        val body = fetchText("$RELAY_URL/$session/status?version=$version") ?: return null
        return try {
            val json = JSONObject(body)
            val endgame = json.optJSONArray("endgame")
            val done = json.optJSONObject("done")
            val text = if (json.length() == 0) "Tracker is running" else buildString {
                json.keys().forEach { key ->
                    if ((key == "endgame" && endgame != null) || key == "towerClears") return@forEach
                    if (isNotEmpty()) append('\n')
                    val value = json.get(key)
                    append(key).append(": ")
                    append(if (value is String) value else value.toString())
                }
                if (endgame != null && endgame.length() > 0) {
                    if (isNotEmpty()) append("\n\n")
                    append(getString(R.string.endgame_modes))
                    for (index in 0 until endgame.length()) {
                        val mode = endgame.optString(index)
                        val label = if (done?.optBoolean(mode) == true) R.string.mode_recorded else R.string.mode_waiting
                        append('\n').append(getString(label, mode))
                    }
                    val tower = json.optJSONObject("towerClears")
                    if (tower != null) {
                        val count = tower.optInt("count")
                        append('\n').append(resources.getQuantityString(R.plurals.tower_clears, count, count))
                        if (tower.has("latestDurationMs")) {
                            val seconds = tower.optLong("latestDurationMs") / 1000
                            append(getString(R.string.tower_latest_clear, seconds / 60, seconds % 60))
                        }
                    } else {
                        append('\n').append(getString(R.string.tower_clear_hint))
                    }
                }
            }
            RelayStatus(json.optLong("packets"), text)
        } catch (_: Exception) {
            null
        }
    }

    companion object {
        private const val REQUEST_NOTIFICATIONS = 1
        private const val REQUEST_VPN = 2
        private const val RELAY_URL = "https://api-v2.encore.moe/api/map-relay"
        private const val UPDATE_API = "https://api-v2.encore.moe/api/tracker-update"
        private const val RELEASES = "https://github.com/encore2moe/encore-tracker/releases/latest"
        private val RELEASE_VERSION = Regex("[0-9]+\\.[0-9]+\\.[0-9]+")
    }
}
