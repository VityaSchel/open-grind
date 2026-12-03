package org.opengrind.voice

import kotlin.math.ceil
import kotlin.math.floor

data class GestureRect(val left: Int, val top: Int, val right: Int, val bottom: Int) {
	companion object {
		fun of(x: Double, y: Double, width: Double, height: Double, density: Double): GestureRect? {
			if (listOf(x, y, width, height).any { !it.isFinite() } || width <= 0 || height <= 0) return null
			return GestureRect(
				left = floor(x * density).toInt(),
				top = floor(y * density).toInt(),
				right = ceil((x + width) * density).toInt(),
				bottom = ceil((y + height) * density).toInt(),
			)
		}
	}
}
