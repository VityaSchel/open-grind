package org.opengrind.push

enum class RelayStop(val wire: String) {
	Unverified("unverified"),
	Outdated("outdated"),
	Alarm("alarm"),
	;

	companion object {
		fun of(wire: String?): RelayStop? = entries.firstOrNull { it.wire == wire }
	}
}
