package moe.encore.tracker

import android.os.SystemClock
import java.util.ArrayDeque

object TrackerState {
    @Volatile
    var running: Boolean = false
        private set

    @Volatile
    var message: String = "Stopped"
        private set

    @Volatile
    var session: String? = null
        private set

    @Volatile
    var startedAt: Long = 0
        private set

    private val logs = ArrayDeque<String>()

    @Synchronized
    fun start(session: String) {
        running = true
        this.session = session
        startedAt = SystemClock.elapsedRealtime()
        message = "Tracker starting…"
        logs.clear()
    }

    @Synchronized
    fun stop(message: String = "Stopped") {
        running = false
        this.message = message
    }

    @Synchronized
    fun addLog(line: String) {
        if (logs.size == 200) logs.removeFirst()
        logs.addLast(line)
    }

    @Synchronized
    fun logSnapshot(): List<String> = logs.toList()
}
