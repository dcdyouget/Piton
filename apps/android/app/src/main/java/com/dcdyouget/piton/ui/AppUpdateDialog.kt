package com.dcdyouget.piton.ui

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.dcdyouget.piton.BuildConfig
import com.dcdyouget.piton.core.AppUpdate
import com.dcdyouget.piton.core.AppUpdates
import java.time.Instant

@Composable
internal fun AppUpdateDialog(onClose: () -> Unit) {
    val context = LocalContext.current
    var attempt by remember { mutableIntStateOf(0) }
    var result by remember(attempt) { mutableStateOf<AppUpdate?>(null) }
    var browserFailed by remember(attempt) { mutableStateOf(false) }
    LaunchedEffect(attempt) { result = AppUpdates.check(BuildConfig.VERSION_NAME) }
    val update = result
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(if (update is AppUpdate.Available) "Piton ${update.version} is available" else "Piton updates") },
        text = {
            Text(when (update) {
                null -> "Checking for updates…"
                AppUpdate.Current -> "You have Piton ${BuildConfig.VERSION_NAME}. No newer stable version is available."
                AppUpdate.Offline -> "Couldn’t load the Piton download catalog. Try again later."
                AppUpdate.InvalidCatalog -> "Couldn’t verify the Android release in the Piton download catalog."
                is AppUpdate.Expired -> "Piton ${update.version} is available, but its GitHub download has expired."
                is AppUpdate.Available -> if (browserFailed) "Couldn’t open GitHub. Check that a browser is installed and try again."
                    else "You have Piton ${BuildConfig.VERSION_NAME}. Sign in to GitHub to download the ZIP, then extract and install the signed APK."
            })
        },
        confirmButton = {
            when (update) {
                is AppUpdate.Available -> TextButton(onClick = {
                    if (update.canOpen(Instant.now())) {
                        try {
                            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(update.url)))
                            onClose()
                        } catch (_: ActivityNotFoundException) {
                            browserFailed = true
                        }
                    } else {
                        result = AppUpdate.Expired(update.version)
                    }
                }) { Text("Open GitHub") }
                AppUpdate.Offline, AppUpdate.InvalidCatalog, is AppUpdate.Expired ->
                    TextButton(onClick = { attempt++ }) { Text("Check again") }
                else -> TextButton(onClick = onClose) { Text("Close") }
            }
        },
        dismissButton = {
            if (update != null && update != AppUpdate.Current) {
                TextButton(onClick = onClose) { Text("Close") }
            }
        },
    )
}
