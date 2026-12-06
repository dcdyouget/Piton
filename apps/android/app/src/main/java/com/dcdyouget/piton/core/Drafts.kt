package com.dcdyouget.piton.core

import android.content.Context

class Drafts(private val context: Context, private val profile: () -> String) {
    private val prefs get() = context.getSharedPreferences("piton-drafts-${profile()}", Context.MODE_PRIVATE)

    fun load(key: String): String = prefs.getString(key, null) ?: ""

    fun save(key: String, text: String) {
        val edit = prefs.edit()
        if (text.isBlank()) edit.remove(key) else edit.putString(key, text)
        edit.apply()
    }

    companion object {
        const val NEW_SESSION = "new-session"
    }
}
