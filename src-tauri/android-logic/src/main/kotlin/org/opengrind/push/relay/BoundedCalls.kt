package org.opengrind.push.relay

import java.util.concurrent.ExecutionException
import java.util.concurrent.Executor
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

class BoundedCalls(private val threads: Executor) {
	fun <T : Any> within(limitMs: Long, call: () -> T): T? {
		val task = FutureTask(call)
		threads.execute(task)
		return try {
			task.get(limitMs.coerceAtLeast(0L), TimeUnit.MILLISECONDS)
		} catch (e: TimeoutException) {
			task.cancel(false)
			null
		} catch (e: ExecutionException) {
			null
		}
	}
}
