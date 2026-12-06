package com.dcdyouget.piton.core

import org.junit.Assert.*
import org.junit.Test

class LinkAttemptGateTest {
    @Test fun closingOrDisconnectingRejectsALateVerification() {
        val gate = LinkAttemptGate()
        val pending = gate.begin()
        gate.cancel()
        assertFalse(gate.isCurrent(pending))
    }

    @Test fun newerVerificationCannotBeReplacedByAnOlderCompletion() {
        val gate = LinkAttemptGate()
        val old = gate.begin()
        val current = gate.begin()
        assertFalse(gate.isCurrent(old))
        assertTrue(gate.isCurrent(current))
        gate.cancel()
        assertFalse(gate.isCurrent(current))
    }
}
