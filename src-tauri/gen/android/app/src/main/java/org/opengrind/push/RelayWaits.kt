package org.opengrind.push

import android.os.SystemClock
import org.opengrind.push.relay.ProofWaits

open class RelayWaits : ProofWaits(SystemClock::elapsedRealtime)
