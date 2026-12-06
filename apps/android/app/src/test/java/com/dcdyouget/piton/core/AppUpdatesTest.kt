package com.dcdyouget.piton.core

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdatesTest {
    private val url = "https://github.com/dcdyouget/Piton/actions/runs/812/artifacts/963"
    private val expiry = "2030-03-04T12:13:14.000Z"
    private val now = Instant.parse("2030-03-01T00:00:00Z")

    private fun artifact(version: String) = """{
        "platform":"android-arm64","kind":"installer","file":"piton-$version-android-arm64.apk",
        "size":128,"sha256":"${"a".repeat(64)}",
        "delivery":"github-actions-artifact","downloadFormat":"zip","url":"$url","expiresAt":"$expiry"
    }"""

    private fun catalog(version: String = "1.0.1", files: String = artifact(version)) = """{
        "schema":1,"product":"piton","purpose":"downloads","version":"$version","commit":"${"b".repeat(40)}","artifacts":[$files]
    }"""

    @Test fun offersNewerStableAndRechecksTheExpiryAtHandoff() {
        val result = AppUpdates.evaluate(catalog(), "1.0.0", now) as AppUpdate.Available
        assertEquals("1.0.1", result.version)
        assertEquals(url, result.url)
        assertTrue(result.canOpen(now))
        assertFalse(result.canOpen(Instant.parse(expiry)))
    }

    @Test fun comparesNumericVersionPartsAndSupportsInstalledPrereleases() {
        assertEquals(AppUpdate.Current, AppUpdates.evaluate(catalog(), "1.0.1", now))
        assertEquals(AppUpdate.Current, AppUpdates.evaluate(catalog("1.0.9"), "1.0.10", now))
        assertTrue(AppUpdates.evaluate(catalog("1.0.10"), "1.0.9", now) is AppUpdate.Available)
        assertTrue(AppUpdates.evaluate(catalog(), "1.0.1-rc.2", now) is AppUpdate.Available)
        assertEquals(AppUpdate.Current, AppUpdates.evaluate(catalog(), "1.0.2-alpha", now))
        assertEquals(AppUpdate.InvalidCatalog, AppUpdates.evaluate(catalog("2.0.0-rc.1"), "1.0.0", now))
        for (bad in listOf("01.0.0", "1.0", "1.0.1-", "1.0.1-01")) {
            assertEquals(AppUpdate.InvalidCatalog, AppUpdates.evaluate(catalog(), bad, now))
        }
    }

    @Test fun expiredOrInvalidDatesNeverGiveUsAnAction() {
        val expired = AppUpdate.Expired("1.0.1")
        assertEquals(expired, AppUpdates.evaluate(catalog(), "1.0.0", Instant.parse(expiry)))
        assertEquals(expired, AppUpdates.evaluate(catalog(), "1.0.0", Instant.parse(expiry).plusSeconds(1)))
        for (bad in listOf("2030-02-31T00:00:00Z", "2030-03-01T12:00:00+08:00", "bad")) {
            assertEquals(AppUpdate.InvalidCatalog, AppUpdates.evaluate(catalog().replace(expiry, bad), "1.0.0", now))
        }
    }

    @Test fun rejectsUntrustedOrAmbiguousAndroidDownloads() {
        val wrongUrls = listOf(
            url.replace("https:", "http:"), url.replace("github.com", "github.com.attacker.example"),
            url.replace("dcdyouget", "other"), url.replace("/Piton/", "/Other/"), "$url?token=x",
            "$url#download", url.replace("/812/", "/0/"), url.replace("/963", "/../963"),
        )
        val file = artifact("1.0.1")
        val invalid = wrongUrls.map { catalog().replace(url, it) } + listOf(
            "{}", "[]", "broken", catalog() + "{}", catalog(files = ""), catalog(files = "$file,$file"),
            catalog().replace("\"schema\":1", "\"schema\":\"1\""),
            catalog().replace("\"piton\"", "\"zeron\""), catalog().replace("downloads", "updates"),
            catalog().replace("a".repeat(64), "broken"), catalog().replace("b".repeat(40), "broken"),
            catalog().replace("\"size\":128", "\"size\":0"),
            catalog().replace("\"android-arm64\"", "\"android-x64\""), catalog().replace("installer", "archive"),
            catalog().replace("github-actions-artifact", "oss"), catalog().replace("\"zip\"", "\"apk\""),
            catalog().replace("piton-1.0.1-android-arm64.apk", "piton-1.0.0-android-arm64.apk"),
        )
        for (body in invalid) assertEquals(body, AppUpdate.InvalidCatalog, AppUpdates.evaluate(body, "1.0.0", now))
    }

    private class Response(private val code: Int, private val body: String) :
        HttpURLConnection(URL("https://example.invalid")) {
        var closed = false
        override fun getResponseCode() = code
        override fun getInputStream() = body.byteInputStream()
        override fun disconnect() { closed = true }
        override fun usingProxy() = false
        override fun connect() = Unit
    }

    @Test fun rejectsRedirectsHttpErrorsAndOversizedResponses() {
        val success = Response(200, catalog())
        assertEquals(catalog(), AppUpdates.fetchCatalog(success))
        assertTrue(success.closed)
        assertFalse(success.useCaches)
        for (bad in listOf(Response(302, "{}"), Response(404, "{}"), Response(200, " ".repeat(65537)))) {
            assertThrows(IOException::class.java) { AppUpdates.fetchCatalog(bad) }
            assertTrue(bad.closed)
            assertFalse(bad.instanceFollowRedirects)
        }
    }
}
