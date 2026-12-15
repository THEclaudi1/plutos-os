// The approval key: a P-256 key made inside the Secure Enclave. Its private half
// never leaves the Enclave, and every signature needs Face ID or Touch ID at that
// moment (or the passcode, on a phone without biometrics). There is no software
// fallback: without the Enclave, create() rejects with E_OTHER.
//
// JS reaches it as NativeModules.ApprovalKey (see src/native/approvalKey.ts).
// It rejects with exactly E_CANCELLED, E_INVALIDATED or E_OTHER, and logs nothing.
import Foundation
import LocalAuthentication
import React
import Security

@objc(ApprovalKey)
final class ApprovalKey: NSObject {
  private static let tag = Data("org.plutos.phone.approval".utf8)
  /// Where the biometry set at creation is kept, to tell a changed set from other failures.
  private static let stateService = "org.plutos.phone.approval.biometry"

  // Signing waits for the person; keep that off the main thread and the JS thread.
  private let queue = DispatchQueue(label: "org.plutos.phone.approval")

  @objc static func requiresMainQueueSetup() -> Bool { false }

  @objc(create:reject:)
  func create(_ resolve: @escaping RCTPromiseResolveBlock, reject: @escaping RCTPromiseRejectBlock) {
    queue.async {
      do {
        resolve(try Self.makeKey())
      } catch let failure as Failure {
        reject(failure.code, failure.message, nil)
      } catch {
        reject("E_OTHER", "The approval key could not be made.", nil)
      }
    }
  }

  @objc(sign:reason:resolve:reject:)
  func sign(
    _ message: String, reason: String,
    resolve: @escaping RCTPromiseResolveBlock, reject: @escaping RCTPromiseRejectBlock
  ) {
    queue.async {
      do {
        resolve(try Self.signature(of: message, reason: reason))
      } catch let failure as Failure {
        reject(failure.code, failure.message, nil)
      } catch {
        reject("E_OTHER", "The answer could not be signed.", nil)
      }
    }
  }

  @objc(remove:reject:)
  func remove(_ resolve: @escaping RCTPromiseResolveBlock, reject: @escaping RCTPromiseRejectBlock) {
    queue.async {
      Self.deleteKey()
      resolve(nil)
    }
  }

  // MARK: - The key

  private struct Failure: Error {
    let code: String
    let message: String
    static let cancelled = Failure(code: "E_CANCELLED", message: "The person cancelled.")
    static let invalidated = Failure(code: "E_INVALIDATED", message: "The approval key is gone or no longer valid.")
    static let other = Failure(code: "E_OTHER", message: "The approval key is unavailable.")
  }

  /// Makes a new key, replacing any old one, and returns the base64 of its
  /// 65-byte uncompressed public point.
  private static func makeKey() throws -> String {
    deleteKey()

    let probe = LAContext()
    var probeError: NSError?
    let hasBiometry =
      probe.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &probeError)
      // Locked out still means biometrics are enrolled; the key stays tied to them.
      || (probeError?.domain == LAErrorDomain && probeError?.code == LAError.biometryLockout.rawValue)

    // .biometryCurrentSet: a new fingerprint or face makes the key unusable.
    // .userPresence: the passcode, for phones without biometrics.
    var flags: SecAccessControlCreateFlags = [.privateKeyUsage]
    flags.insert(hasBiometry ? .biometryCurrentSet : .userPresence)

    guard
      let access = SecAccessControlCreateWithFlags(
        kCFAllocatorDefault, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, nil)
    else { throw Failure.other }

    let attributes: [String: Any] = [
      kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
      kSecAttrKeySizeInBits as String: 256,
      kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
      kSecPrivateKeyAttrs as String: [
        kSecAttrIsPermanent as String: true,
        kSecAttrApplicationTag as String: tag,
        kSecAttrAccessControl as String: access,
      ],
    ]
    // No Secure Enclave (or no passcode set): this fails, and there is no fallback.
    guard let key = SecKeyCreateRandomKey(attributes as CFDictionary, nil),
      let pub = SecKeyCopyPublicKey(key),
      let raw = SecKeyCopyExternalRepresentation(pub, nil) as Data?,
      raw.count == 65, raw.first == 0x04
    else {
      deleteKey()
      throw Failure.other
    }

    if hasBiometry, let state = probe.evaluatedPolicyDomainState {
      saveBiometryState(state)
    }
    return raw.base64EncodedString()
  }

  /// Signs the UTF-8 message: ECDSA over SHA-256, DER, base64. Shows the system
  /// prompt with the reason.
  private static func signature(of message: String, reason: String) throws -> String {
    let context = LAContext()
    context.localizedReason = reason
    // No "Enter Password" button: a biometry-bound key cannot use the passcode.
    context.localizedFallbackTitle = ""
    context.touchIDAuthenticationAllowableReuseDuration = 0

    let query: [String: Any] = [
      kSecClass as String: kSecClassKey,
      kSecAttrKeyClass as String: kSecAttrKeyClassPrivate,
      kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
      kSecAttrApplicationTag as String: tag,
      kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
      kSecReturnRef as String: true,
      kSecUseAuthenticationContext as String: context,
    ]
    var item: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &item)
    guard status == errSecSuccess else {
      throw failure(for: NSError(domain: NSOSStatusErrorDomain, code: Int(status)))
    }
    guard let found = item, CFGetTypeID(found) == SecKeyGetTypeID() else { throw Failure.other }
    let key = found as! SecKey

    var cfError: Unmanaged<CFError>?
    guard
      let sig = SecKeyCreateSignature(
        key, .ecdsaSignatureMessageX962SHA256, Data(message.utf8) as CFData, &cfError) as Data?
    else {
      let error = cfError?.takeRetainedValue() as Error?
      throw failure(for: error as NSError?)
    }
    return sig.base64EncodedString()
  }

  private static func failure(for error: NSError?) -> Failure {
    guard let error else { return .other }
    if error.domain == LAErrorDomain {
      switch LAError.Code(rawValue: error.code) {
      case .userCancel?, .appCancel?: return .cancelled
      default: return .other
      }
    }
    if error.domain == NSOSStatusErrorDomain {
      switch OSStatus(error.code) {
      case errSecUserCanceled: return .cancelled
      case errSecItemNotFound: return .invalidated
      case errSecAuthFailed: return biometrySetChanged() ? .invalidated : .other
      default: return .other
      }
    }
    return .other
  }

  // MARK: - Keychain housekeeping

  private static func deleteKey() {
    let query: [String: Any] = [
      kSecClass as String: kSecClassKey,
      kSecAttrApplicationTag as String: tag,
    ]
    SecItemDelete(query as CFDictionary)
    SecItemDelete(stateQuery() as CFDictionary)
  }

  /// True when the key was bound to a biometry set and today's set differs.
  private static func biometrySetChanged() -> Bool {
    guard let saved = loadBiometryState() else { return false }
    let context = LAContext()
    var error: NSError?
    _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
    guard let now = context.evaluatedPolicyDomainState else {
      // Biometrics were turned off or all removed: the bound key cannot be used again.
      return error?.code == LAError.biometryNotEnrolled.rawValue
    }
    return now != saved
  }

  private static func stateQuery() -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: stateService,
      kSecAttrAccount as String: "current",
    ]
  }

  private static func saveBiometryState(_ state: Data) {
    var add = stateQuery()
    add[kSecValueData as String] = state
    add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    SecItemDelete(stateQuery() as CFDictionary)
    SecItemAdd(add as CFDictionary, nil)
  }

  private static func loadBiometryState() -> Data? {
    var query = stateQuery()
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var item: CFTypeRef?
    guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess else { return nil }
    return item as? Data
  }
}
