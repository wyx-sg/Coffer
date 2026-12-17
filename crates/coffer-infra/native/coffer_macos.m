// Minimal Objective-C C-ABI shim for Security.framework Keychain, LocalAuthentication
// Touch ID and LOCAL_PEERTOKEN / SecCode checks. Compiled only with the
// `macos-privileged` Cargo feature (never linked into zero-entitlement CLI/proxy).

#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <LocalAuthentication/LocalAuthentication.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <bsm/audit.h>
#include <string.h>

long coffer_keychain_load(const char* service_c, const char* account_c, unsigned char* out, long out_cap) {
    @autoreleasepool {
        if (service_c == NULL || account_c == NULL || out == NULL) {
            return -2;
        }
        NSString* service = [NSString stringWithUTF8String:service_c];
        NSString* account = [NSString stringWithUTF8String:account_c];
        if (service == nil || account == nil) {
            return -2;
        }
        NSDictionary* query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
            (__bridge id)kSecReturnData: @YES,
            (__bridge id)kSecMatchLimit: (__bridge id)kSecMatchLimitOne,
        };
        CFTypeRef result = NULL;
        OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        if (status == errSecItemNotFound) {
            return -1;
        }
        if (status != errSecSuccess || result == NULL) {
            return -2;
        }
        NSData* data = (__bridge_transfer NSData*)result;
        if ((long)data.length > out_cap) {
            return -3;
        }
        memcpy(out, data.bytes, data.length);
        return (long)data.length;
    }
}

int coffer_keychain_store(const char* service_c, const char* account_c, const unsigned char* data_bytes, long data_len) {
    @autoreleasepool {
        if (service_c == NULL || account_c == NULL || data_bytes == NULL || data_len <= 0) {
            return -2;
        }
        NSString* service = [NSString stringWithUTF8String:service_c];
        NSString* account = [NSString stringWithUTF8String:account_c];
        if (service == nil || account == nil) {
            return -2;
        }
        NSData* data = [NSData dataWithBytes:data_bytes length:(NSUInteger)data_len];
        NSDictionary* query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
        };
        NSDictionary* attrs = @{
            (__bridge id)kSecValueData: data,
            (__bridge id)kSecAttrAccessible: (__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        };
        OSStatus status = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)attrs);
        if (status == errSecItemNotFound) {
            NSMutableDictionary* add = [query mutableCopy];
            [add addEntriesFromDictionary:attrs];
            status = SecItemAdd((__bridge CFDictionaryRef)add, NULL);
        }
        return status == errSecSuccess ? 0 : -1;
    }
}

int coffer_touchid_evaluate(const char* reason_c) {
    @autoreleasepool {
        if (reason_c == NULL) {
            return 2;
        }
        LAContext* context = [[LAContext alloc] init];
        NSError* error = nil;
        LAPolicy policy = LAPolicyDeviceOwnerAuthenticationWithBiometrics;
        if (![context canEvaluatePolicy:policy error:&error]) {
            if ([context canEvaluatePolicy:LAPolicyDeviceOwnerAuthentication error:&error]) {
                policy = LAPolicyDeviceOwnerAuthentication;
            } else {
                return 2;
            }
        }
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        __block int outcome = 2;
        NSString* reason = [NSString stringWithUTF8String:reason_c];
        [context evaluatePolicy:policy
                localizedReason:reason
                          reply:^(BOOL success, NSError* authError) {
                              (void)authError;
                              outcome = success ? 0 : 1;
                              dispatch_semaphore_signal(sem);
                          }];
        dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
        return outcome;
    }
}

int coffer_uds_verify_peer(int fd, const char* team_id, const char* bundle_id) {
    @autoreleasepool {
        if (fd < 0 || team_id == NULL || bundle_id == NULL) {
            return -2;
        }
        audit_token_t token;
        socklen_t len = sizeof(token);
        memset(&token, 0, sizeof(token));
        if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &len) != 0) {
            return -1;
        }
        CFDataRef token_data = CFDataCreate(NULL, (const UInt8*)&token, (CFIndex)sizeof(token));
        if (token_data == NULL) {
            return -2;
        }
        const void* keys[] = { kSecGuestAttributeAudit };
        const void* values[] = { token_data };
        CFDictionaryRef attrs = CFDictionaryCreate(
            NULL, keys, values, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        SecCodeRef guest = NULL;
        OSStatus status = SecCodeCopyGuestWithAttributes(NULL, attrs, kSecCSDefaultFlags, &guest);
        CFRelease(attrs);
        CFRelease(token_data);
        if (status != noErr || guest == NULL) {
            return -2;
        }
        NSString* req_str = [NSString stringWithFormat:
            @"anchor apple generic and identifier \"%s\" and certificate leaf[subject.OU] = \"%s\"",
            bundle_id, team_id];
        SecRequirementRef requirement = NULL;
        status = SecRequirementCreateWithString((__bridge CFStringRef)req_str, kSecCSDefaultFlags, &requirement);
        if (status == noErr) {
            status = SecCodeCheckValidity(guest, kSecCSDefaultFlags, requirement);
        }
        if (requirement != NULL) {
            CFRelease(requirement);
        }
        CFRelease(guest);
        return status == noErr ? 0 : 1;
    }
}
