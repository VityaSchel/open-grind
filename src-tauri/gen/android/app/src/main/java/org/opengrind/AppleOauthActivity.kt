package org.opengrind

class AppleOauthActivity : IsolatedSignInActivity() {
	override val signIn get() = SIGN_IN

	companion object {
		private val SIGN_IN = IsolatedSignIn(profile = "apple-oauth", tag = "AppleOauth")

		fun clearIsolatedProfile() = SIGN_IN.clearProfile()

		fun dismiss() = SIGN_IN.dismiss()
	}
}
