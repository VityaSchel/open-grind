package org.opengrind

import android.content.Intent
import android.os.Build

object Extras {
	// Android 13's typed getParcelableExtra is broken (b/232589966), as AndroidX's IntentCompat notes
	fun intent(
		holder: Intent,
		name: String,
	): Intent? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
		holder.getParcelableExtra(name, Intent::class.java)
	} else {
		@Suppress("DEPRECATION")
		holder.getParcelableExtra(name) as? Intent
	}
}
