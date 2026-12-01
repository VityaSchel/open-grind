package org.opengrind.push

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import java.util.concurrent.TimeUnit
import org.opengrind.push.relay.Upkeep

class RelayJobService : JobService() {
	override fun onStartJob(params: JobParameters): Boolean {
		RelayUpkeep.settled(applicationContext)
		return when (params.jobId) {
			REGISTER_JOB_ID -> startRegistration(params)
			ORPHAN_JOB_ID -> startOrphanCleanup(params)
			CHECK_JOB_ID -> startUpkeep(params, forceCheck = true)
			MOVE_JOB_ID -> startUpkeep(params, forceCheck = false)
			REENROLL_JOB_ID -> startReenrollment(params)
			else -> false
		}
	}

	override fun onStopJob(params: JobParameters): Boolean {
		if (params.jobId in UPKEEP_JOB_IDS) RelayUpkeep.stop()
		return true
	}

	private fun startRegistration(params: JobParameters): Boolean {
		if (!due(this)) return false
		val context = applicationContext
		RelayRegistration.later {
			val outcome = if (due(context)) RelayRegistration.register(context) else RelayOutcome.Done
			jobFinished(params, outcome == RelayOutcome.Failed)
		}
		return true
	}

	private fun startOrphanCleanup(params: JobParameters): Boolean {
		if (!RelayPairing.orphansPending(this)) return false
		val context = applicationContext
		RelayRegistration.later {
			val tokens = RelayRegistration.deleteOrphans(context)
			val records = RelayPairing.maintenance(context).unenrollOrphans()
			jobFinished(params, RelayOutcome.Failed in setOf(tokens, records))
		}
		return true
	}

	private fun startUpkeep(params: JobParameters, forceCheck: Boolean): Boolean {
		if (!RelayPairing.paired(this)) return false
		val context = applicationContext
		RelayUpkeep.later {
			val upkeep = RelayUpkeep.maintain(context, forceCheck)
			if (upkeep == Upkeep.Gone) RelayReenrollment.recordGone(context, spread = params.jobId == CHECK_JOB_ID)
			jobFinished(params, upkeep == Upkeep.Retry)
		}
		return true
	}

	private fun startReenrollment(params: JobParameters): Boolean {
		if (!RelayPairing.paired(this)) return false
		val context = applicationContext
		RelayUpkeep.later {
			RelayReenrollment.tryNow(context)
			jobFinished(params, false)
		}
		return true
	}

	companion object {
		private const val REGISTER_JOB_ID = 4713
		private const val ORPHAN_JOB_ID = 4714
		private const val CHECK_JOB_ID = 4715
		private const val MOVE_JOB_ID = 4716
		private const val REENROLL_JOB_ID = 4717
		private const val STOP_RETRY_JOB_ID = 4718
		private val UPKEEP_JOB_IDS = setOf(CHECK_JOB_ID, MOVE_JOB_ID, REENROLL_JOB_ID)
		private val CHECK_PERIOD_MS = TimeUnit.HOURS.toMillis(1)
		private val CHECK_FLEX_MS = TimeUnit.MINUTES.toMillis(30)
		private val STOP_RETRY_MS = TimeUnit.MINUTES.toMillis(15)

		fun schedule(context: Context) = scheduleJob(context, REGISTER_JOB_ID)

		fun cancel(context: Context) = cancelJob(context, REGISTER_JOB_ID)

		fun registerIfDue(context: Context): Boolean {
			if (!due(context)) return false
			schedule(context)
			return true
		}

		fun scheduleOrphanCleanup(context: Context, expedited: Boolean = false) {
			if (expedited && scheduledExpedited(context, ORPHAN_JOB_ID)) return
			scheduleJob(context, ORPHAN_JOB_ID)
		}

		fun cancelOrphanCleanup(context: Context) = cancelJob(context, ORPHAN_JOB_ID)

		fun scheduleEndpointMove(context: Context) = scheduleJob(context, MOVE_JOB_ID)

		fun scheduleStopRetry(context: Context) {
			val job = JobInfo.Builder(STOP_RETRY_JOB_ID, ComponentName(context, RelayJobService::class.java))
				.setMinimumLatency(STOP_RETRY_MS)
				.setPersisted(true)
				.build()
			context.getSystemService(JobScheduler::class.java).schedule(job)
		}

		fun scheduleReenrollment(context: Context, delayMs: Long) {
			val job = onNetwork(context, REENROLL_JOB_ID).setMinimumLatency(delayMs).build()
			context.getSystemService(JobScheduler::class.java).schedule(job)
		}

		fun cancelReenrollment(context: Context) = cancelJob(context, REENROLL_JOB_ID)

		fun scheduleHourlyCheck(context: Context) {
			val scheduler = context.getSystemService(JobScheduler::class.java)
			val pending = scheduler.getPendingJob(CHECK_JOB_ID)
			if (pending?.intervalMillis == CHECK_PERIOD_MS && pending.flexMillis == CHECK_FLEX_MS) return
			val job = JobInfo.Builder(CHECK_JOB_ID, ComponentName(context, RelayJobService::class.java))
				.setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
				.setPeriodic(CHECK_PERIOD_MS, CHECK_FLEX_MS)
				.setPersisted(true)
				.build()
			scheduler.schedule(job)
		}

		fun cancelUpkeep(context: Context) = UPKEEP_JOB_IDS.forEach { cancelJob(context, it) }

		private fun scheduleJob(context: Context, jobId: Int) {
			context.getSystemService(JobScheduler::class.java).schedule(onNetwork(context, jobId).build())
		}

		private fun scheduledExpedited(context: Context, jobId: Int): Boolean {
			if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return false
			return runCatching {
				val job = onNetwork(context, jobId).setExpedited(true).build()
				context.getSystemService(JobScheduler::class.java).schedule(job) == JobScheduler.RESULT_SUCCESS
			}.getOrDefault(false)
		}

		private fun onNetwork(context: Context, jobId: Int) =
			JobInfo.Builder(jobId, ComponentName(context, RelayJobService::class.java))
				.setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
				.setPersisted(true)

		private fun cancelJob(context: Context, jobId: Int) {
			context.getSystemService(JobScheduler::class.java).cancel(jobId)
		}

		private fun due(context: Context): Boolean =
			PushSettings.mode(context) == PushMode.Fast &&
				PushSettings.fastSource(context) == FastSource.Relay &&
				PushSettings.notificationsEnabled(context) &&
				RelayPairing.broken(context) == null &&
				RelayPairing.ledger(context).registrationDue()
	}
}
