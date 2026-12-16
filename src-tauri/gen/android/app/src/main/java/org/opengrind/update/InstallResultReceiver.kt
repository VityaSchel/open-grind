package org.opengrind.update

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import org.opengrind.Extras

class InstallResultReceiver : android.content.BroadcastReceiver() {
	private val hiddenPackageManagerStatusExtra =
		"android.content.pm.extra.LEGACY_STATUS"

	override fun onReceive(
		context: Context,
		intent: Intent,
	) {
		val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
		val packageManagerStatus =
			intent.getIntExtra(hiddenPackageManagerStatusExtra, 0)
		val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
		val sessionId = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1)
		val live = ApkInstaller.isLive(sessionId)
		val target = intent.getStringExtra(ApkInstaller.EXTRA_INSTALL_TARGET) ?: context.packageName

		if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
			if (live) Extras.intent(intent, Intent.EXTRA_INTENT)?.let(PendingConfirmation::offer)
			return
		}
		if (ApkInstaller.replacesThisApp(context, target)) {
			UpdateLedger.record(
				context = context,
				status = status,
				packageManagerStatus = packageManagerStatus,
				message = message,
			)
		}
		if (live) {
			InstallEvents.deliver(
				InstallStatus.outcomeOf(
					status = status,
					packageManagerStatus = packageManagerStatus,
					message = message,
					packageName = target,
				),
			)
		}
	}
}

object PendingConfirmation : Handoff<Intent>()
