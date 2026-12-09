package moe.encore.tracker

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Rect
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
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors

class MainActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private val pollExecutor = Executors.newSingleThreadExecutor()
    private lateinit var toggleButton: Button
    private lateinit var importButton: Button
    private lateinit var liveMapButton: Button
    private lateinit var updateButton: Button
    private lateinit var statusText: TextView
    private lateinit var endgamePanel: View
    private lateinit var otherEndgame: TextView
    private lateinit var towerToggle: Button
    private lateinit var towerDetails: TextView
    private lateinit var trafficHint: TextView
    private lateinit var logToggle: Button
    private lateinit var logText: TextView
    private var logVisible = false
    private var towerExpanded = false
    private var pollInFlight = false
    private var statusSession: String? = null
    private var lastStatus: RelayStatus? = null
    private val languages by lazy {
        val data = JSONArray(assets.open("game-languages.json").bufferedReader().use { it.readText() })
        List(data.length()) { index ->
            val row = data.getJSONObject(index)
            GameLanguage(row.getString("code"), row.getString("name"), row.getJSONObject("labels"))
        }
    }
    private var languageIndex = -1
    private val version by lazy { packageManager.getPackageInfo(packageName, 0).versionName.orEmpty() }

    private data class RelayStatus(
        val packets: Long,
        val text: String,
        val otherEndgame: String,
        val towerLabel: String?,
        val towerDetails: String,
        val body: String,
    )

    private data class GameLanguage(val code: String, val name: String, val labels: JSONObject) {
        fun label(name: String) = labels.optString(name, name)
    }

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
        endgamePanel = findViewById(R.id.endgame_panel)
        otherEndgame = findViewById(R.id.other_endgame)
        towerToggle = findViewById(R.id.tower_toggle)
        towerDetails = findViewById(R.id.tower_details)
        towerExpanded = savedInstanceState?.getBoolean(TOWER_EXPANDED) ?: false
        trafficHint = findViewById(R.id.traffic_hint)
        logToggle = findViewById(R.id.log_toggle)
        logText = findViewById(R.id.log_text)
        setupLanguagePicker()

        toggleButton.setOnClickListener {
            if (TrackerState.running) stopTracker() else requestStart()
        }
        towerToggle.setOnClickListener {
            towerExpanded = !towerExpanded
            renderEndgame(lastStatus)
            if (towerExpanded) towerDetails.post {
                if (towerDetails.isShown) {
                    towerDetails.requestRectangleOnScreen(Rect(0, 0, towerDetails.width, towerDetails.lineHeight * 2))
                }
            }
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

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean(TOWER_EXPANDED, towerExpanded)
        super.onSaveInstanceState(outState)
    }

    private fun setupLanguagePicker() {
        val preferences = getPreferences(MODE_PRIVATE)
        val savedLanguage = preferences.getString("language", null)
        languageIndex = languages.indexOfFirst { it.code == savedLanguage }
        val button = findViewById<Button>(R.id.language_button)
        fun updateButton() {
            val language = languages.getOrNull(languageIndex)
            button.text = language?.let { getString(R.string.selected_language, it.name) }
                ?: getString(R.string.choose_language)
        }
        updateButton()
        button.setOnClickListener {
            val choices = listOf(getString(R.string.website_language)) + languages.map { it.name }
            AlertDialog.Builder(this).setTitle(R.string.choose_language)
                .setSingleChoiceItems(choices.toTypedArray(), languageIndex + 1) { dialog, selected ->
                    languageIndex = selected - 1
                    preferences.edit().putString("language", languages.getOrNull(languageIndex)?.code).apply()
                    updateButton()
                    lastStatus = lastStatus?.let { parseStatus(it.body) }
                    if (TrackerState.running) renderStatus()
                    dialog.dismiss()
                }.show()
        }
    }

    private fun openSite(path: (String) -> String) {
        val session = TrackerState.session ?: return
        val languageQuery = languages.getOrNull(languageIndex)?.let { "&lang=${it.code}" }.orEmpty()
        openUrl("https://encore.moe/${path(session)}$languageQuery")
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
            renderEndgame(null)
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
                val body = fetchText("$RELAY_URL/$session/status?version=$version")
                handler.post {
                    pollInFlight = false
                    if (!isDestroyed && TrackerState.running && TrackerState.session == session) {
                        val status = body?.let { parseStatus(it) }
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
        renderEndgame(status)
    }

    private fun renderEndgame(status: RelayStatus?) {
        val label = status?.towerLabel
        val other = status?.otherEndgame.orEmpty()
        endgamePanel.visibility = if (label != null || other.isNotEmpty()) View.VISIBLE else View.GONE
        otherEndgame.visibility = if (other.isNotEmpty()) View.VISIBLE else View.GONE
        otherEndgame.text = other
        towerToggle.visibility = if (label != null) View.VISIBLE else View.GONE
        towerDetails.visibility = if (label != null && towerExpanded) View.VISIBLE else View.GONE
        if (label == null) return
        towerToggle.text = getString(R.string.tower_toggle, label, if (towerExpanded) "▴" else "▾")
        if (Build.VERSION.SDK_INT >= 30) {
            towerToggle.stateDescription = getString(if (towerExpanded) R.string.expanded else R.string.collapsed)
        }
        val details = status.towerDetails
        if (towerDetails.text.toString() != details) towerDetails.text = details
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

    private fun parseStatus(body: String): RelayStatus? {
        return try {
            val json = JSONObject(body)
            val endgame = json.optJSONArray("endgame")
            val done = json.optJSONObject("done")
            val language = languages.getOrElse(languageIndex) { languages.first() }
            val text = if (json.length() == 0) "Tracker is running" else buildString {
                json.keys().forEach { key ->
                    if ((key == "endgame" && endgame != null) || key == "towerClears") return@forEach
                    if (isNotEmpty()) append('\n')
                    val value = json.get(key)
                    append(key).append(": ")
                    if (value is JSONArray && (key == "checklist" || key == "extras")) {
                        append((0 until value.length()).joinToString(", ") { language.label(value.optString(it)) })
                    } else append(value)
                }
            }
            var towerLabel: String? = null
            val other = (0 until (endgame?.length() ?: 0)).mapNotNull { index ->
                val mode = endgame?.optString(index).orEmpty()
                val label = getString(if (done?.optBoolean(mode) == true) R.string.mode_recorded else R.string.mode_waiting, language.label(mode))
                if (mode == TOWER_MODE) {
                    towerLabel = label
                    null
                } else label
            }.joinToString("\n")
            RelayStatus(json.optLong("packets"), text, other, towerLabel, formatTowerDetails(json.optJSONObject("towerClears")), body)
        } catch (_: Exception) {
            null
        }
    }

    private fun formatTowerDetails(tower: JSONObject?): String {
        if (tower == null) return getString(R.string.tower_clear_hint)
        val count = tower.optInt("count")
        val areas = tower.optJSONArray("areas")
        val groups = (0 until (areas?.length() ?: 0)).mapNotNull { areas?.optJSONObject(it) }
        val mixed = groups.map { it.optInt("difficulty") }.filter { it > 0 }.distinct().size > 1
        return buildString {
            append(resources.getQuantityString(R.plurals.tower_clears, count, count))
            if (groups.isEmpty() && tower.has("latestDurationMs")) {
                val seconds = tower.optLong("latestDurationMs") / 1000
                append(getString(R.string.tower_latest_clear, seconds / 60, seconds % 60))
            }
            for (group in groups) {
                val area = group.optInt("area")
                val difficulty = group.optInt("difficulty")
                val title = when {
                    area <= 0 -> getString(R.string.tower_other_floors)
                    mixed -> getString(R.string.tower_difficulty_area, difficulty, area)
                    else -> getString(R.string.tower_area, area)
                }
                append("\n\n").append(title)
                val floors = group.optJSONArray("floors") ?: continue
                for (index in 0 until floors.length()) {
                    val floor = floors.optJSONObject(index) ?: continue
                    val number = floor.optInt("floor")
                    val label = if (number > 0) getString(R.string.tower_floor, number)
                        else getString(R.string.tower_floor_id, floor.optInt("floorId"))
                    val time = if (floor.has("durationMs")) {
                        val seconds = floor.optLong("durationMs") / 1000
                        getString(R.string.tower_duration, seconds / 60, seconds % 60)
                    } else {
                        FINISH_TIME.format(Instant.ofEpochMilli(floor.optLong("finishedAt")))
                    }
                    append('\n').append(label).append("  ·  ").append(time)
                }
            }
        }
    }

    companion object {
        private const val REQUEST_NOTIFICATIONS = 1
        private const val REQUEST_VPN = 2
        private const val TOWER_MODE = "Tower of Adversity"
        private const val TOWER_EXPANDED = "towerExpanded"
        private val FINISH_TIME = DateTimeFormatter.ofPattern("HH:mm:ss 'UTC'").withZone(ZoneOffset.UTC)
        private const val RELAY_URL = "https://api-v2.encore.moe/api/map-relay"
        private const val UPDATE_API = "https://api-v2.encore.moe/api/tracker-update"
        private const val RELEASES = "https://github.com/encore2moe/encore-tracker/releases/latest"
        private val RELEASE_VERSION = Regex("[0-9]+\\.[0-9]+\\.[0-9]+")
    }
}
