package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GestureRectTest {
	@Test
	fun `page pixels become device pixels that cover the whole element`() {
		assertEquals(
			GestureRect(left = 787, top = 1837, right = 919, bottom = 1970),
			GestureRect.of(x = 300.0, y = 700.0, width = 50.0, height = 50.2, density = 2.625),
		)
	}

	@Test
	fun `an element without an area excludes nothing`() {
		assertNull(GestureRect.of(x = 1.0, y = 1.0, width = 0.0, height = 5.0, density = 1.0))
		assertNull(GestureRect.of(x = 1.0, y = 1.0, width = 5.0, height = -1.0, density = 1.0))
	}

	@Test
	fun `a position that is not a finite number excludes nothing`() {
		assertNull(GestureRect.of(x = Double.NaN, y = 1.0, width = 5.0, height = 5.0, density = 1.0))
		assertNull(GestureRect.of(x = 1.0, y = 1.0, width = Double.POSITIVE_INFINITY, height = 5.0, density = 1.0))
	}
}
