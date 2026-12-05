// Disposable E2E fixture. Compile into the run directory, never install globally.
// Creates/deletes only <executable directory>/keychain/piton-test.keychain-db.
// Password is accepted on stdin; this never changes the default/search-list Keychain.
import Foundation
import Security

SecKeychainSetUserInteractionAllowed(false)
let bytes = FileHandle.standardInput.readDataToEndOfFile()
guard let input = try? JSONSerialization.jsonObject(with: bytes) as? [String: String],
      let operation = input["operation"], let password = input["password"] else { exit(2) }
let executable = URL(fileURLWithPath: CommandLine.arguments[0]).standardizedFileURL
let run = executable.deletingLastPathComponent()
guard run.lastPathComponent.hasPrefix("piton-e2e-"),
      run.deletingLastPathComponent().lastPathComponent == ".local" else { exit(3) }
let path = run.appendingPathComponent("keychain/piton-test.keychain-db").path
var keychain: SecKeychain?
var status: OSStatus
if operation == "create" {
    guard !FileManager.default.fileExists(atPath: path) else { exit(4) }
    status = path.withCString { file in password.withCString { secret in
        SecKeychainCreate(file, UInt32(password.utf8.count), secret, false, nil, &keychain)
    }}
    guard status == errSecSuccess, let keychain = keychain else {
        print("temporary Keychain create failed: \(status)"); exit(5)
    }
    status = password.withCString { SecKeychainUnlock(keychain, UInt32(password.utf8.count), $0, true) }
} else if operation == "delete" {
    if !FileManager.default.fileExists(atPath: path) { print("ok"); exit(0) }
    status = SecKeychainOpen(path, &keychain)
    guard status == errSecSuccess, let keychain = keychain else {
        print("temporary Keychain open failed: \(status)"); exit(6)
    }
    status = SecKeychainDelete(keychain)
} else { exit(7) }
guard status == errSecSuccess else { print("temporary Keychain operation failed: \(status)"); exit(8) }
print("ok")
