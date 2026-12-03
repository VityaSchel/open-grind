package org.opengrind.voice

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.UUID

@InvokeArg
internal class StartArgs {
	var session: Long = 0
}

@InvokeArg
internal class GestureRectArgs {
	var x: Double = 0.0
	var y: Double = 0.0
	var width: Double = 0.0
	var height: Double = 0.0
}

@InvokeArg
internal class GestureExclusionArgs {
	var rect: GestureRectArgs? = null
}

@TauriPlugin
class VoicePlugin(private val firstActivity: Activity) : Plugin(firstActivity) {
	private val microphone = Microphone(firstActivity.applicationContext)
	private val permission = MicrophonePermission(RefusalMemory(firstActivity.applicationContext))
	private val awaitingPermission = mutableListOf<Invoke>()
	private var asking: Activity? = null

	@Command
	fun access(invoke: Invoke) {
		val activity = VoiceScreen.activity
		when {
			activity == null -> resolve(invoke, MicrophoneState.HIDDEN)
			!microphone.isPresent() -> resolve(invoke, MicrophoneState.NO_MICROPHONE)
			!microphone.isPermitted() -> requestPermission(invoke, activity)
			else -> {
				permission.onGranted()
				resolve(invoke, permittedState())
			}
		}
	}

	@Command
	fun start(invoke: Invoke) {
		VoiceCapture.start(
			context = firstActivity.applicationContext,
			session = invoke.parseArgs(StartArgs::class.java).session,
		)
		invoke.resolve()
	}

	@Command
	fun setGestureExclusion(invoke: Invoke) {
		val rect = invoke.parseArgs(GestureExclusionArgs::class.java).rect
		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
			val activity = VoiceScreen.activity ?: firstActivity
			webViewIn(activity.findViewById(android.R.id.content))?.let { webView ->
				webView.systemGestureExclusionRects = listOfNotNull(rect?.let { inDevicePixels(it, webView) })
			}
		}
		invoke.resolve()
	}

	override fun onDestroy(activity: AppCompatActivity) {
		if (asking === activity) answer(MicrophoneState.DECLINED)
	}

	private fun permittedState() = when {
		microphone.isBlocked() -> MicrophoneState.BLOCKED
		microphone.isMuted() -> MicrophoneState.MUTED
		else -> MicrophoneState.GRANTED
	}

	private fun requestPermission(invoke: Invoke, activity: Activity) {
		awaitingPermission += invoke
		if (asking != null) return
		asking = activity
		permission.onAsked(showsRationale = showsRationale(activity), nowMs = SystemClock.elapsedRealtime())
		try {
			activity.launchPermissionRequest { granted ->
				if (asking !== activity) return@launchPermissionRequest
				answer(
					permission.onAnswered(
						isGranted = granted,
						showsRationale = showsRationale(activity),
						nowMs = SystemClock.elapsedRealtime(),
					),
				)
			}
		} catch (_: Exception) {
			answer(MicrophoneState.DECLINED)
		}
	}

	private fun answer(state: MicrophoneState) {
		asking = null
		val invokes = awaitingPermission.toList()
		awaitingPermission.clear()
		invokes.forEach { resolve(it, state) }
	}

	private fun resolve(invoke: Invoke, state: MicrophoneState) =
		invoke.resolve(JSObject().apply { put("state", state.wire) })

	private fun showsRationale(activity: Activity): Boolean =
		activity.shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)

	private fun Activity.launchPermissionRequest(onResult: (Boolean) -> Unit) {
		lateinit var launcher: ActivityResultLauncher<String>
		launcher = (this as ComponentActivity).activityResultRegistry.register(
			"org.opengrind.permission.${UUID.randomUUID()}",
			ActivityResultContracts.RequestPermission(),
		) { granted ->
			Handler(Looper.getMainLooper()).post { launcher.unregister() }
			onResult(granted)
		}
		try {
			launcher.launch(Manifest.permission.RECORD_AUDIO)
		} catch (e: Exception) {
			launcher.unregister()
			throw e
		}
	}

	private fun inDevicePixels(rect: GestureRectArgs, webView: WebView): Rect? =
		GestureRect.of(
			x = rect.x,
			y = rect.y,
			width = rect.width,
			height = rect.height,
			density = webView.resources.displayMetrics.density.toDouble(),
		)?.let { Rect(it.left, it.top, it.right, it.bottom) }

	private fun webViewIn(view: View?): WebView? = when (view) {
		is WebView -> view
		is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { webViewIn(view.getChildAt(it)) }
		else -> null
	}
}
