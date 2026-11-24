package org.opengrind

import android.app.Application
import io.crates.keyring.Keyring
import org.opengrind.push.PushSettings
import org.opengrind.push.RelayUpkeep

class OpenGrindApplication : Application() {
	override fun onCreate() {
		super.onCreate()
		Keyring.initializeNdkContext(this)
		if (Application.getProcessName() != packageName) return
		runCatching { PushSettings.migrateFastSource(this) }
		RelayUpkeep.resumeKillSwitch(this)
	}
}
