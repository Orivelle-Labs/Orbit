import CryptoKit
import Foundation
import LocalAuthentication
import Security

private typealias HardwareKey = SecureEnclave.P256.KeyAgreement.PrivateKey
private struct Envelope: Codable {
    let version: Int
    let hardwareBlob: Data
    let peer: Data
    let salt: Data
    let wrapped: Data
}

// The caller owns both buffers. Only a 32-byte key crosses this boundary in
// cleartext. The enclave private key has no persistent Keychain item.
@_cdecl("orbit_device_key")
public func deviceKey(_ wrap: Int32, _ input: UnsafePointer<UInt8>, _ size: Int32,
                      _ scope: UnsafePointer<UInt8>, _ output: UnsafeMutablePointer<UInt8>,
                      _ capacity: Int32) -> Int32 {
    guard SecureEnclave.isAvailable else { return -1 }
    let context = LAContext()
    context.interactionNotAllowed = true
    defer { context.invalidate() }
    let info = Data(bytes: scope, count: 32)
    func derive(_ shared: SharedSecret, _ salt: Data) -> SymmetricKey {
        shared.hkdfDerivedSymmetricKey(using: SHA256.self, salt: salt, sharedInfo: info, outputByteCount: 32)
    }
    do {
        if wrap == 1 {
            guard size == 32, let policy = SecAccessControlCreateWithFlags(
                nil, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, [], nil) else { return 0 }
            let device = try HardwareKey(accessControl: policy, authenticationContext: context)
            let ephemeral = P256.KeyAgreement.PrivateKey()
            let shared = try ephemeral.sharedSecretFromKeyAgreement(with: device.publicKey)
            let salt = SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) }
            let key = SymmetricKey(data: UnsafeBufferPointer(start: input, count: 32))
            let envelope = Envelope(version: 1, hardwareBlob: device.dataRepresentation,
                                    peer: ephemeral.publicKey.x963Representation, salt: salt,
                                    wrapped: try AES.KeyWrap.wrap(key, using: derive(shared, salt)))
            let result = try JSONEncoder().encode(envelope)
            guard result.count <= capacity else { return 0 }
            result.copyBytes(to: output, count: result.count)
            return Int32(result.count)
        }
        let stored = try JSONDecoder().decode(Envelope.self, from: Data(bytes: input, count: Int(size)))
        guard stored.version == 1, stored.wrapped.count == 40, stored.salt.count == 32,
              stored.peer.count == 65, capacity >= 32 else { return 0 }
        let device = try HardwareKey(dataRepresentation: stored.hardwareBlob, authenticationContext: context)
        let peer = try P256.KeyAgreement.PublicKey(x963Representation: stored.peer)
        let shared = try device.sharedSecretFromKeyAgreement(with: peer)
        let key = try AES.KeyWrap.unwrap(stored.wrapped, using: derive(shared, stored.salt))
        guard key.bitCount == 256 else { return 0 }
        key.withUnsafeBytes { output.update(from: $0.bindMemory(to: UInt8.self).baseAddress!, count: 32) }
        return 32
    } catch {
        return 0
    }
}
