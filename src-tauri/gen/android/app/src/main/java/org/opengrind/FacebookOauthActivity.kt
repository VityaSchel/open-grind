package org.opengrind

class FacebookOauthActivity : IsolatedSignInActivity() {
	override val signIn get() = SIGN_IN

	companion object {
		private val SIGN_IN = IsolatedSignIn(profile = "facebook-oauth", tag = "FacebookOauth")

		fun clearIsolatedProfile() = SIGN_IN.clearProfile()

		fun dismiss() = SIGN_IN.dismiss()
	}
}
