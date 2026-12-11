package org.opengrind

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.TextView
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.android.material.button.MaterialButton
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import org.opengrind.disguise.Disguise
import org.opengrind.language.NativeLanguage
import org.opengrind.push.AppForeground
import org.opengrind.push.PushNotifier
import org.opengrind.voice.VoiceScreen

class AppActivity : TauriActivity() {
	private data class WebInsets(
		val top: Double,
		val bottom: Double,
		val left: Double,
		val right: Double,
		val imeVisible: Boolean,
	) {
		fun toJavascript() = "{ top: $top, bottom: $bottom, left: $left, right: $right, ime: $imeVisible }"
	}

	@Volatile private var webInsets = WebInsets(top = 0.0, bottom = 0.0, left = 0.0, right = 0.0, imeVisible = false)
	private var sentWebInsets: WebInsets? = null
	@Volatile private var backGestureProgress = 0f
	private var webViewRef: WebView? = null
	private var pendingWebViewWarning: WebViewSupport.Status? = null
	private var shownWebViewWarning = false
	private val hoverRepair = WebViewHoverRepair(context = this, webView = { webViewRef })
	private val talkBack by lazy {
		TalkBackWatch(context = this) { running ->
			webViewRef?.evaluateJavascript("window.__AndroidOnTalkBackChange?.($running)", null)
		}
	}

	override val handleBackNavigation = false

	private val backGestureCallback = object : OnBackPressedCallback(true) {
		override fun handleOnBackPressed() {
			val webView = webViewRef
			if (webView == null) {
				fallThrough()
				return
			}
			webView.evaluateJavascript(
				"try { window.__AndroidOnBackGesture?.() } catch (error) { console.error(error); true; }"
			) { result ->
				if (result != "false") {
					if (webView.canGoBack()) webView.goBack() else fallThrough()
				}
			}
		}

		private fun fallThrough() {
			isEnabled = false
			onBackPressedDispatcher.onBackPressed()
			isEnabled = true
		}
	}

	inner class InsetsInterface {
		@JavascriptInterface fun top() = webInsets.top
		@JavascriptInterface fun bottom() = webInsets.bottom
		@JavascriptInterface fun left() = webInsets.left
		@JavascriptInterface fun right() = webInsets.right
		@JavascriptInterface fun imeVisible() = webInsets.imeVisible
	}

	private val backProgressCallback = object : OnBackPressedCallback(true) {
		override fun handleOnBackStarted(backEvent: BackEventCompat) {
			backGestureProgress = 0f
			webViewRef?.evaluateJavascript("window.__AndroidOnBackGestureStart?.()", null)
		}

		override fun handleOnBackProgressed(backEvent: BackEventCompat) {
			backGestureProgress = backEvent.progress
		}

		override fun handleOnBackCancelled() {
			backGestureProgress = 0f
			webViewRef?.evaluateJavascript("window.__AndroidOnBackGestureCancel?.()", null)
		}

		override fun handleOnBackPressed() {
			isEnabled = false
			onBackPressedDispatcher.onBackPressed()
			isEnabled = true
		}
	}

	inner class BackInterface {
		@JavascriptInterface fun gestureProgress() = backGestureProgress

		@JavascriptInterface fun moveTaskToBack() {
			runOnUiThread { this@AppActivity.moveTaskToBack(true) }
		}
	}
	
	override fun onCreate(savedInstanceState: Bundle?) {
		enableEdgeToEdge()
		pendingWebViewWarning = WebViewSupport.current(
			context = this,
			minSupportedMajor = BuildConfig.MIN_SUPPORTED_WEBVIEW_MAJOR,
		).takeIf { it.disposition == WebViewSupport.Disposition.WARNING }
		if (isRelaunch(savedInstanceState)) intent.removeExtra(PushNotifier.EXTRA_DEEPLINK)
		super.onCreate(savedInstanceState)
		VoiceScreen.onCreate(this)
		Disguise.ensureLauncherEntry(this)
		AppForeground.catchUpPollingOnLeave(this)

		onBackPressedDispatcher.addCallback(this, backGestureCallback)

		WindowInsetsControllerCompat(window, window.decorView).apply {
			isAppearanceLightStatusBars = false
			isAppearanceLightNavigationBars = false
		}
		
		ViewCompat.setOnApplyWindowInsetsListener(findViewById<View>(android.R.id.content)) { view, insets ->
			val bars = insets.getInsets(
				WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
			)
			val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
			val isImeVisible = insets.isVisible(WindowInsetsCompat.Type.ime())
			val density = resources.displayMetrics.density.toDouble()
			
			val nextInsets = WebInsets(
				top = bars.top / density,
				bottom = if (isImeVisible) 0.0 else bars.bottom / density,
				left = bars.left / density,
				right = bars.right / density,
				imeVisible = isImeVisible,
			)
			webInsets = nextInsets
			
			val bottomMargin = if (isImeVisible) ime.bottom else 0
			webViewRef?.let { wv ->
				(wv.layoutParams as? ViewGroup.MarginLayoutParams)?.let { params ->
					if (params.bottomMargin != bottomMargin) {
						params.bottomMargin = bottomMargin
						wv.layoutParams = params
					}
				}
			}
			
			val webView = webViewRef
			if (webView != null && nextInsets != sentWebInsets) {
				sentWebInsets = nextInsets
				webView.evaluateJavascript("window.__reapplyInsets?.(${nextInsets.toJavascript()})", null)
			}
			
			ViewCompat.onApplyWindowInsets(view, insets)
		}
	}
	
	override fun onStart() {
		super.onStart()
		VoiceScreen.onStart(this)
	}

	override fun onStop() {
		VoiceScreen.onStop(this)
		super.onStop()
	}

	override fun onDestroy() {
		talkBack.stop()
		super.onDestroy()
	}

	override fun onNewIntent(intent: Intent) {
		setIntent(intent)
		super.onNewIntent(intent)
	}

	override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
		hoverRepair.observe(event)
		return super.dispatchGenericMotionEvent(event)
	}

	override fun dispatchTouchEvent(event: MotionEvent): Boolean {
		hoverRepair.observe(event)
		return super.dispatchTouchEvent(event)
	}

	override fun onWebViewCreate(webView: WebView) {
		super.onWebViewCreate(webView)
		webViewRef = webView
		webView.settings.setGeolocationEnabled(false)
		webView.isHapticFeedbackEnabled = false
		webView.addJavascriptInterface(InsetsInterface(), "__AndroidInsets")
		webView.addJavascriptInterface(BackInterface(), "__AndroidBack")
		webView.addJavascriptInterface(talkBack, "__AndroidTalkBack")
		talkBack.start()
		// Registered here, not in onCreate: Tauri's AppPlugin adds its own back
		// callback while the plugins load, and only the last one added gets the
		// gesture progress. Move this earlier and the progress stops arriving.
		backProgressCallback.remove()
		onBackPressedDispatcher.addCallback(this, backProgressCallback)
		maybeWarnAboutWebView()
	}

	private fun isRelaunch(savedInstanceState: Bundle?) =
		savedInstanceState != null || (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0

	private fun maybeWarnAboutWebView() {
		val warning = pendingWebViewWarning ?: return
		val webView = webViewRef ?: return
		if (shownWebViewWarning) return
		shownWebViewWarning = true
		webView.visibility = WebView.INVISIBLE

		val localized = NativeLanguage.localized(this)
		val view = layoutInflater.inflate(R.layout.dialog_webview_warning, null, false)
		view.findViewById<TextView>(R.id.dialog_title).text = localized.getString(R.string.webview_warning_title)
		view.findViewById<TextView>(R.id.dialog_message).text = buildWebViewWarningMessage(localized, warning)

		val dialog = MaterialAlertDialogBuilder(this, R.style.ThemeOverlay_OpenGrind_WebViewDialog)
			.setView(view)
			.setCancelable(false)
			.create()

		view.findViewById<MaterialButton>(R.id.button_update).apply {
			text = localized.getString(R.string.webview_warning_update)
			setOnClickListener {
				dialog.dismiss()
				openWebViewUpdate(warning)
				revealWebView()
			}
		}
		view.findViewById<MaterialButton>(R.id.button_continue).apply {
			text = localized.getString(R.string.webview_warning_continue)
			setOnClickListener {
				dialog.dismiss()
				revealWebView()
			}
		}

		dialog.show()
	}

	private fun revealWebView() {
		webViewRef?.visibility = WebView.VISIBLE
	}

	private fun buildWebViewWarningMessage(localized: Context, status: WebViewSupport.Status): String {
		val provider = status.packageName ?: localized.getString(R.string.webview_warning_unknown_provider)
		val version = status.versionName ?: localized.getString(R.string.webview_warning_unknown_version)
		val description = localized.getString(R.string.webview_warning_description, status.minSupportedMajor.toString())
		val detected = localized.getString(R.string.webview_warning_detected, provider, version)
		return "$description\n\n$detected"
	}

	private fun openWebViewUpdate(status: WebViewSupport.Status) {
		val packageName = status.packageName
		val intents = buildList {
			if (packageName != null) {
				add(Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=$packageName")))
				add(
					Intent(
						Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
						Uri.parse("package:$packageName"),
					),
				)
			}
			add(Intent(Settings.ACTION_SETTINGS))
		}

		for (intent in intents) {
			try {
				startActivity(intent)
				return
			} catch (_: ActivityNotFoundException) {
			}
		}
	}
}
