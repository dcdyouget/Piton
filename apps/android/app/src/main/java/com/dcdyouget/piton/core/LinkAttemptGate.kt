package com.dcdyouget.piton.core

/** Main-thread fence for non-cooperative native/network verification completions. */
internal class LinkAttemptGate {
    private var generation = 0L
    fun begin(): Long = ++generation
    fun cancel() { generation++ }
    fun isCurrent(attempt: Long): Boolean = attempt == generation
}
