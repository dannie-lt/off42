package cc.off42.office.comm

import android.content.Context

/** COM42 and NOT42 do no background work: calls are polled while the app runs, notes never use the network. */
object Background {
    @Suppress("UNUSED_PARAMETER")
    fun schedule(context: Context) = Unit
}
