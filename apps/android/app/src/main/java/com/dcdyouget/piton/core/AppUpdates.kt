package com.dcdyouget.piton.core

import com.google.gson.GsonBuilder
import com.google.gson.JsonObject
import com.google.gson.JsonParseException
import com.google.gson.Strictness
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.time.Instant
import java.time.format.DateTimeParseException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal sealed interface AppUpdate {
    data object Current : AppUpdate
    data object InvalidCatalog : AppUpdate
    data object Offline : AppUpdate
    data class Expired(val version: String) : AppUpdate
    data class Available(val version: String, val url: String, val expiresAt: Instant) : AppUpdate {
        fun canOpen(now: Instant) = now < expiresAt
    }
}

internal object AppUpdates {
    private const val catalogUrl = "https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json"
    private const val maxCatalogBytes = 65536
    private val json = GsonBuilder().setStrictness(Strictness.STRICT).create()
    private val versionPattern = Regex("""(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)""")
    private const val prereleaseId = "(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
    private val prerelease = Regex("""$prereleaseId(?:\.$prereleaseId)*""")
    private val artifactUrl = Regex("""https://github\.com/dcdyouget/Piton/actions/runs/[1-9][0-9]*/artifacts/[1-9][0-9]*""")
    private val commitHash = Regex("[0-9a-f]{40}")
    private val apkHash = Regex("[0-9a-f]{64}")
    private val timestamp = Regex("""\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{3})?Z""")

    suspend fun check(installed: String): AppUpdate = withContext(Dispatchers.IO) {
        try {
            val connection = URL(catalogUrl).openConnection() as HttpURLConnection
            evaluate(fetchCatalog(connection), installed, Instant.now())
        } catch (_: IOException) {
            AppUpdate.Offline
        }
    }

    internal fun fetchCatalog(connection: HttpURLConnection): String {
        try {
            connection.instanceFollowRedirects = false
            connection.useCaches = false
            connection.connectTimeout = 10000
            connection.readTimeout = 10000
            if (connection.responseCode != HttpURLConnection.HTTP_OK) throw IOException("Catalog unavailable")
            return connection.inputStream.use { input ->
                val bytes = ByteArrayOutputStream()
                val buffer = ByteArray(4096)
                while (true) {
                    val count = input.read(buffer)
                    if (count == -1) break
                    if (bytes.size() + count > maxCatalogBytes) throw IOException("Catalog too large")
                    bytes.write(buffer, 0, count)
                }
                bytes.toString("UTF-8")
            }
        } finally {
            connection.disconnect()
        }
    }

    internal fun evaluate(body: String, installed: String, now: Instant): AppUpdate {
        val catalog = try {
            json.fromJson(body, JsonObject::class.java)
        } catch (_: JsonParseException) {
            null
        } ?: return AppUpdate.InvalidCatalog
        if (catalog["schema"]?.toString() != "1" || catalog.string("product") != "piton" ||
            catalog.string("purpose") != "downloads" || catalog.string("commit")?.matches(commitHash) != true) {
            return AppUpdate.InvalidCatalog
        }

        val version = catalog.string("version") ?: return AppUpdate.InvalidCatalog
        val latest = versionParts(version) ?: return AppUpdate.InvalidCatalog
        val current = versionParts(installed.substringBefore('-')) ?: return AppUpdate.InvalidCatalog
        val suffix = installed.substringAfter('-', "")
        val isPrerelease = '-' in installed
        if (isPrerelease && (installed.length > 80 || !prerelease.matches(suffix))) return AppUpdate.InvalidCatalog
        val artifacts = catalog["artifacts"]?.takeIf { it.isJsonArray }?.asJsonArray ?: return AppUpdate.InvalidCatalog
        val file = artifacts.mapNotNull { it.takeIf { it.isJsonObject }?.asJsonObject }
            .singleOrNull { it.string("platform") == "android-arm64" } ?: return AppUpdate.InvalidCatalog
        val size = file["size"]?.takeIf { it.isJsonPrimitive && it.asJsonPrimitive.isNumber }?.asString?.toLongOrNull()
        if (size == null || size <= 0 || file.string("sha256")?.matches(apkHash) != true) return AppUpdate.InvalidCatalog
        if (file.string("kind") != "installer" || file.string("delivery") != "github-actions-artifact" ||
            file.string("downloadFormat") != "zip" || file.string("file") != "piton-$version-android-arm64.apk") {
            return AppUpdate.InvalidCatalog
        }
        val url = file.string("url")?.takeIf(artifactUrl::matches) ?: return AppUpdate.InvalidCatalog
        val expiry = file.string("expiresAt")?.takeIf(timestamp::matches) ?: return AppUpdate.InvalidCatalog
        val expiresAt = try {
            Instant.parse(expiry)
        } catch (_: DateTimeParseException) {
            return AppUpdate.InvalidCatalog
        }
        if (expiresAt.toString() != expiry.replace(".000Z", "Z")) return AppUpdate.InvalidCatalog
        val difference = latest.indices.firstOrNull { latest[it] != current[it] }
        val newer = if (difference == null) isPrerelease else latest[difference] > current[difference]
        if (!newer) return AppUpdate.Current
        if (expiresAt <= now) return AppUpdate.Expired(version)
        return AppUpdate.Available(version, url, expiresAt)
    }

    private fun JsonObject.string(key: String): String? =
        get(key)?.takeIf { it.isJsonPrimitive && it.asJsonPrimitive.isString }?.asString

    private fun versionParts(version: String) =
        version.takeIf { it.length <= 80 && versionPattern.matches(it) }?.split('.')?.map { it.toBigInteger() }
}
