package org.opengrind.push

enum class RelayStop(val wire: String) {
	Unverified("unverified"),
	Outdated("outdated"),
	ServerChanged("server-changed"),
	;

	companion object {
		fun of(wire: String?): RelayStop? = entries.firstOrNull { it.wire == wire }
	}
}
