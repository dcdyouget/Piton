package com.dcdyouget.piton.core

import android.content.Context
import android.system.Os
import android.util.AtomicFile
import java.io.File
import org.json.JSONObject
import uniffi.zeron_core.PitonLinkIdentity

/** App-private, non-backed-up credentials; never reads or migrates Zeron storage. */
class CredentialStore(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "piton-link.json"))

    class StoredLink(val identity: PitonLinkIdentity, val key: String) {
        override fun toString() = "StoredLink(endpoint=${identity.endpoint}, key=<redacted>)"
    }

    fun stored(): StoredLink? = runCatching {
        val json = JSONObject(file.openRead().use { it.readBytes().toString(Charsets.UTF_8) })
        require(json.getString("profileId").matches(Regex("[0-9a-f]{64}")))
        StoredLink(PitonLinkIdentity(
            endpoint = json.getString("endpoint"), serverId = json.getString("serverId"),
            spaceId = json.getString("spaceId"), userId = json.getString("userId"),
            orgId = json.getString("orgId"), profileId = json.getString("profileId"),
        ), json.getString("key"))
    }.getOrNull()

    fun store(link: StoredLink) {
        val i = link.identity
        val json = JSONObject().put("endpoint", i.endpoint).put("serverId", i.serverId)
            .put("spaceId", i.spaceId).put("userId", i.userId).put("orgId", i.orgId)
            .put("profileId", i.profileId).put("key", link.key)
        val stream = file.startWrite()
        try {
            Os.fchmod(stream.fd, 384) // 0600
            stream.write(json.toString().toByteArray(Charsets.UTF_8))
            file.finishWrite(stream)
        } catch (error: Exception) {
            file.failWrite(stream)
            throw error
        }
    }

    fun clear() = file.delete()
}
