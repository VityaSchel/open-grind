package org.opengrind.push

enum class RelaySetupStage(val wire: String) {
	CheckingServer("checking-server"),
	WaitingForDistributor("waiting-for-distributor"),
	SendingProof("sending-proof"),
	WaitingForProof("waiting-for-proof"),
	Confirming("confirming"),
	WaitingForToken("waiting-for-token"),
}
