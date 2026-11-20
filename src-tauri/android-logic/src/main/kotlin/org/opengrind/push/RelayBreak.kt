package org.opengrind.push

enum class RelayBreak(val wire: String) {
	EndpointChanged("endpoint-changed"),
	Unregistered("unregistered"),
	DistributorGone("distributor-gone"),
	RelayKeyChanged("relay-key-changed"),
	AccountChanged("account-changed"),
	RecordGone("record-gone"),
	CredentialRejected("credential-rejected"),
	;

	companion object {
		fun of(wire: String?): RelayBreak? = entries.firstOrNull { it.wire == wire }
	}
}
