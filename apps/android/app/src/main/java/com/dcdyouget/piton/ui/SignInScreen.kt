package com.dcdyouget.piton.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.dcdyouget.piton.core.AppModel

@Composable
fun SignInScreen(model: AppModel) {
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().padding(28.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Piton", style = MaterialTheme.typography.displayMedium)
        Spacer(Modifier.height(12.dp))
        Text("Link to your server to use your devices and coding sessions.")
        Spacer(Modifier.height(28.dp))
        LinkFields(model)
        Spacer(Modifier.height(12.dp))
        TextButton(onClick = { model.startDemo() }) { Text("Explore the offline demo") }
    }
}

@Composable
fun LinkFields(model: AppModel) {
    DisposableEffect(model) { onDispose { model.cancelLink() } }
    var endpoint by remember { mutableStateOf(model.credentials.stored()?.identity?.endpoint ?: "") }
    // Keep the key out of saved instance state and do not reveal a stored key.
    var key by remember { mutableStateOf("") }
    val busy by model.linking.collectAsState()
    val error by model.signInError.collectAsState()
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Link", style = MaterialTheme.typography.titleLarge)
        OutlinedTextField(
            value = endpoint, onValueChange = { endpoint = it }, label = { Text("HTTPS server address") },
            singleLine = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        )
        OutlinedTextField(
            value = key, onValueChange = { key = it }, label = { Text("Link key") },
            singleLine = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        )
        Button(
            onClick = { model.connectLink(endpoint, key); key = "" },
            enabled = !busy && endpoint.isNotBlank() && key.isNotEmpty(),
            modifier = Modifier.fillMaxWidth(),
        ) { Text(if (busy) "Connecting…" else "Connect") }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}
