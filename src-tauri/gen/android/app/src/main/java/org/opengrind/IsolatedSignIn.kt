package org.opengrind

import android.app.Activity
import android.os.Bundle
import android.os.Process
import android.util.Log
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.lang.ref.WeakReference

private fun isolatedProfileSupported() =
	WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)

class IsolatedSignIn(
	private val profile: String,
	private val tag: String,
) {
	@Volatile
	private var live: WeakReference<Activity>? = null

	var startedInProcess = false

	fun attach(activity: Activity) {
		live = WeakReference(activity)
	}

	fun detach(activity: Activity) {
		if (live?.get() === activity) live = null
	}

	fun clearProfile() {
		if (!isolatedProfileSupported()) {
			Log.w(tag, "MULTI_PROFILE unsupported: sign-in shares the app cookie jar")
			return
		}
		runCatching {
			val store = ProfileStore.getInstance().getOrCreateProfile(profile)
			store.cookieManager.removeAllCookies(null)
			store.webStorage.deleteAllData()
			Log.i(tag, "cleared the isolated sign-in profile")
		}.onFailure { Log.w(tag, "isolated sign-in profile not cleared", it) }
	}

	fun isolate(webView: WebView) {
		if (!isolatedProfileSupported()) return
		runCatching {
			WebViewCompat.setProfile(webView, profile)
			Log.i(tag, "sign-in webview isolated in profile $profile")
		}.onFailure { Log.w(tag, "sign-in profile isolation failed", it) }
	}

	fun dismiss() {
		val activity = live?.get() ?: return
		activity.runOnUiThread {
			if (!activity.isFinishing && !activity.isDestroyed) activity.finish()
		}
	}
}

abstract class IsolatedSignInActivity : TauriActivity() {
	protected abstract val signIn: IsolatedSignIn

	override fun onCreate(savedInstanceState: Bundle?) {
		if (savedInstanceState != null && !signIn.startedInProcess) {
			finish()
			Process.killProcess(Process.myPid())
			return
		}
		signIn.startedInProcess = true
		enableEdgeToEdge()
		signIn.clearProfile()
		super.onCreate(savedInstanceState)
		signIn.attach(this)
		val content = findViewById<View>(android.R.id.content)
		ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
			val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
			val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
			view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
			WindowInsetsCompat.CONSUMED
		}
	}

	override fun onWebViewCreate(webView: WebView) {
		super.onWebViewCreate(webView)
		webView.settings.setGeolocationEnabled(false)
		signIn.isolate(webView)
		ViewCompat.requestApplyInsets(webView)
	}

	override fun onDestroy() {
		signIn.detach(this)
		super.onDestroy()
	}
}
