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

#ifndef AXREL_RELEASE_BUILD
static BOOL axrel_dp_unavailable(OSStatus status) {
    return status == (OSStatus)-34018 || status == errSecNotAvailable;
}
#endif

static OSStatus axrel_store_once(NSDictionary* query, NSDictionary* attrs) {
    OSStatus status = SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)attrs);
    if (status == errSecItemNotFound) {
        NSMutableDictionary* add = [query mutableCopy];
        [add addEntriesFromDictionary:attrs];
        status = SecItemAdd((__bridge CFDictionaryRef)add, NULL);
    }
    return status;
}

long axrel_keychain_load(const char* service_c, const char* account_c, unsigned char* out, long out_cap) {
    @autoreleasepool {
        if (service_c == NULL || account_c == NULL || out == NULL || out_cap <= 0) {
            return -2;
        }
        NSString* service = [NSString stringWithUTF8String:service_c];
        NSString* account = [NSString stringWithUTF8String:account_c];
        if (service == nil || account == nil) {
            return -2;
        }
        NSMutableDictionary* query = [@{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
            (__bridge id)kSecReturnData: @YES,
            (__bridge id)kSecMatchLimit: (__bridge id)kSecMatchLimitOne,
        } mutableCopy];
        CFTypeRef result = NULL;
        OSStatus status = errSecNotAvailable;
        if (@available(macOS 10.15, *)) {
            NSMutableDictionary* dp_query = [query mutableCopy];
            [dp_query setObject:@YES forKey:(__bridge id)kSecUseDataProtectionKeychain];
            status = SecItemCopyMatching((__bridge CFDictionaryRef)dp_query, &result);
#ifndef AXREL_RELEASE_BUILD
            // Debug-only fallback for unsigned local binaries lacking a provisioning profile.
            // Release builds fail closed when the Data Protection Keychain is unavailable.
            if (axrel_dp_unavailable(status)) {
                result = NULL;
                status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
            }
#endif
        } else {
            status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        }
        if (status == errSecItemNotFound) {
            return -1;
        }
        if (status != errSecSuccess || result == NULL) {
            return -2;
        }
        NSData* data = (__bridge_transfer NSData*)result;
        if (data.length == 0 || (long)data.length > out_cap) {
            return -3;
        }
        memcpy(out, data.bytes, data.length);
        if ([data isKindOfClass:[NSMutableData class]]) {
            NSMutableData* mut = (NSMutableData*)data;
            memset_s(mut.mutableBytes, mut.length, 0, mut.length);
        }
        return (long)data.length;
    }
}

int axrel_keychain_store(const char* service_c, const char* account_c, const unsigned char* data_bytes, long data_len) {
    @autoreleasepool {
        if (service_c == NULL || account_c == NULL || data_bytes == NULL || data_len <= 0) {
            return -2;
        }
        NSString* service = [NSString stringWithUTF8String:service_c];
        NSString* account = [NSString stringWithUTF8String:account_c];
        if (service == nil || account == nil) {
            return -2;
        }
        NSMutableData* data = [NSMutableData dataWithBytes:data_bytes length:(NSUInteger)data_len];
        NSMutableDictionary* query = [@{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: account,
        } mutableCopy];
        NSDictionary* attrs = @{
            (__bridge id)kSecValueData: data,
            (__bridge id)kSecAttrAccessible: (__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        };
        OSStatus status = errSecNotAvailable;
        if (@available(macOS 10.15, *)) {
            NSMutableDictionary* dp_query = [query mutableCopy];
            [dp_query setObject:@YES forKey:(__bridge id)kSecUseDataProtectionKeychain];
            status = axrel_store_once(dp_query, attrs);
#ifndef AXREL_RELEASE_BUILD
            // Debug-only fallback for unsigned local binaries lacking a provisioning profile.
            // Release builds fail closed when the Data Protection Keychain is unavailable.
            if (axrel_dp_unavailable(status)) {
                status = axrel_store_once(query, attrs);
            }
#endif
        } else {
            status = axrel_store_once(query, attrs);
        }
        memset_s(data.mutableBytes, data.length, 0, data.length);
        return status == errSecSuccess ? 0 : -1;
    }
}

static OSStatus axrel_delete_matching_in_keychain(
    NSString* service,
    NSString* account_prefix,
    BOOL data_protection,
    int* deleted_count
) {
    NSMutableDictionary* list_query = [@{
        (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
        (__bridge id)kSecAttrService: service,
        (__bridge id)kSecReturnAttributes: @YES,
        (__bridge id)kSecMatchLimit: (__bridge id)kSecMatchLimitAll,
    } mutableCopy];
    if (data_protection) {
        [list_query setObject:@YES forKey:(__bridge id)kSecUseDataProtectionKeychain];
    }
    CFTypeRef results = NULL;
    OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)list_query, &results);
    if (status == errSecItemNotFound) {
        return errSecSuccess;
    }
    if (status != errSecSuccess) {
        return status;
    }
    if (results == NULL) {
        return errSecSuccess;
    }
    id results_obj = (__bridge_transfer id)results;
    if (![results_obj isKindOfClass:[NSArray class]]) {
        return errSecSuccess;
    }
    NSArray* items = (NSArray*)results_obj;
    NSString* prev_prefix = [account_prefix stringByAppendingString:@".prev."];
    OSStatus last_err = errSecSuccess;
    for (id entry in items) {
        if (![entry isKindOfClass:[NSDictionary class]]) {
            continue;
        }
        NSDictionary* dict = (NSDictionary*)entry;
        id acct_obj = dict[(__bridge id)kSecAttrAccount];
        if (![acct_obj isKindOfClass:[NSString class]]) {
            continue;
        }
        NSString* acct = (NSString*)acct_obj;
        BOOL matches = [acct isEqualToString:account_prefix]
            || [acct hasPrefix:prev_prefix]
            || ([account_prefix hasSuffix:@"."] && [acct hasPrefix:account_prefix]);
        if (!matches) {
            continue;
        }
        NSMutableDictionary* del_query = [@{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: acct,
        } mutableCopy];
        if (data_protection) {
            [del_query setObject:@YES forKey:(__bridge id)kSecUseDataProtectionKeychain];
        }
        OSStatus del_status = SecItemDelete((__bridge CFDictionaryRef)del_query);
        if (del_status == errSecSuccess) {
            if (deleted_count != NULL) {
                (*deleted_count)++;
            }
        } else if (del_status != errSecItemNotFound) {
            last_err = del_status;
        }
    }
    return last_err;
}

int axrel_keychain_delete(const char* service_c, const char* account_prefix_or_exact) {
    @autoreleasepool {
        if (service_c == NULL || account_prefix_or_exact == NULL) {
            return -2;
        }
        NSString* service = [NSString stringWithUTF8String:service_c];
        NSString* prefix = [NSString stringWithUTF8String:account_prefix_or_exact];
        if (service == nil || prefix == nil || prefix.length == 0) {
            return -2;
        }
        int deleted = 0;
        if (@available(macOS 10.15, *)) {
            OSStatus dp_status =
                axrel_delete_matching_in_keychain(service, prefix, YES, &deleted);
#ifdef AXREL_RELEASE_BUILD
            if (dp_status != errSecSuccess) {
                return -1;
            }
            // Best-effort cleanup of any pre-existing legacy keychain items if present.
            (void)axrel_delete_matching_in_keychain(service, prefix, NO, &deleted);
            return deleted;
#else
            if (dp_status == errSecSuccess) {
                OSStatus legacy_status =
                    axrel_delete_matching_in_keychain(service, prefix, NO, &deleted);
                if (legacy_status != errSecSuccess && !axrel_dp_unavailable(legacy_status)) {
                    return -1;
                }
                return deleted;
            }
            if (axrel_dp_unavailable(dp_status)) {
                OSStatus legacy_status =
                    axrel_delete_matching_in_keychain(service, prefix, NO, &deleted);
                return legacy_status == errSecSuccess ? deleted : -1;
            }
            return -1;
#endif
        } else {
            OSStatus status = axrel_delete_matching_in_keychain(service, prefix, NO, &deleted);
            return status == errSecSuccess ? deleted : -1;
        }
    }
}

int axrel_touchid_evaluate(const char* reason_c, double timeout_secs) {
    @autoreleasepool {
        if (reason_c == NULL) {
            return 2;
        }
        if (timeout_secs < 1.0 || timeout_secs > 3600.0) {
            timeout_secs = 60.0;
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
        __block int outcome = 3;
        NSString* reason = [NSString stringWithUTF8String:reason_c];
        if (reason == nil || reason.length == 0) {
            return 2;
        }
        [context evaluatePolicy:policy
                localizedReason:reason
                          reply:^(BOOL success, NSError* authError) {
                              (void)authError;
                              outcome = success ? 0 : 1;
                              dispatch_semaphore_signal(sem);
                          }];
        dispatch_time_t deadline = dispatch_time(
            DISPATCH_TIME_NOW, (int64_t)(timeout_secs * (double)NSEC_PER_SEC));
        if (dispatch_semaphore_wait(sem, deadline) != 0) {
            [context invalidate];
            dispatch_semaphore_wait(
                sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.0 * (double)NSEC_PER_SEC)));
            return 3;
        }
        return outcome;
    }
}

static BOOL axrel_valid_team_id(const char* team_id) {
    if (team_id == NULL) {
        return NO;
    }
    size_t n = strlen(team_id);
    if (n != 10) {
        return NO;
    }
    for (size_t i = 0; i < n; i++) {
        char c = team_id[i];
        BOOL ok = (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
        if (!ok) {
            return NO;
        }
    }
    return YES;
}

static BOOL axrel_valid_bundle_id(const char* bundle_id) {
    if (bundle_id == NULL) {
        return NO;
    }
    size_t n = strlen(bundle_id);
    if (n == 0 || n > 128) {
        return NO;
    }
    for (size_t i = 0; i < n; i++) {
        char c = bundle_id[i];
        BOOL ok = (c >= 'A' && c <= 'Z')
            || (c >= 'a' && c <= 'z')
            || (c >= '0' && c <= '9')
            || c == '.'
            || c == '-';
        if (!ok) {
            return NO;
        }
    }
    return YES;
}

int axrel_uds_verify_peer(int fd, const char* team_id, const char* bundle_id) {
    @autoreleasepool {
        if (fd < 0 || !axrel_valid_team_id(team_id) || !axrel_valid_bundle_id(bundle_id)) {
            return -2;
        }
        audit_token_t token;
        socklen_t len = sizeof(token);
        memset(&token, 0, sizeof(token));
        if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &len) != 0
            || len != sizeof(audit_token_t)) {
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
        if (attrs == NULL) {
            CFRelease(token_data);
            return -2;
        }
        SecCodeRef guest = NULL;
        OSStatus status = SecCodeCopyGuestWithAttributes(NULL, attrs, kSecCSDefaultFlags, &guest);
        CFRelease(attrs);
        CFRelease(token_data);
        if (status != noErr || guest == NULL) {
            return -2;
        }
        BOOL has_runtime = NO;
        BOOL is_debugged = NO;
        CFDictionaryRef signing_info = NULL;
        OSStatus info_status = SecCodeCopySigningInformation(
            guest,
            kSecCSRequirementInformation | kSecCSSigningInformation | kSecCSDynamicInformation,
            &signing_info);
        if (info_status == noErr && signing_info != NULL) {
            CFTypeRef flags_value = CFDictionaryGetValue(signing_info, kSecCodeInfoFlags);
            if (flags_value != NULL && CFGetTypeID(flags_value) == CFNumberGetTypeID()) {
                long long flags = 0;
                if (CFNumberGetValue((CFNumberRef)flags_value, kCFNumberLongLongType, &flags)) {
                    has_runtime = (flags & kSecCodeSignatureRuntime) != 0;
                }
            }
            CFTypeRef status_value = CFDictionaryGetValue(signing_info, kSecCodeInfoStatus);
            if (status_value != NULL && CFGetTypeID(status_value) == CFNumberGetTypeID()) {
                long long dyn_status = 0;
                if (CFNumberGetValue((CFNumberRef)status_value, kCFNumberLongLongType, &dyn_status)) {
                    is_debugged = (dyn_status & 0x10000000LL) != 0; // CS_DEBUGGED
                }
            }
            CFRelease(signing_info);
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
        return (status == noErr && has_runtime && !is_debugged) ? 0 : 1;
    }
}
