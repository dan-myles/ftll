// Blood cannot import Security.framework's CFStringRef constants as extern service functions.
#include <Security/Security.h>
#include <errno.h>
#include <pthread.h>
#include <string.h>
#include <sys/acl.h>
#include <sys/stat.h>
#include <unistd.h>

// Blood's Stat lacks the owner and macOS ACLs can grant access beyond mode bits.
int ftll_item_private(const char *path, int directory) {
    struct stat st;
    if (lstat(path,&st) || st.st_uid != geteuid()) return 0;
    if (directory ? !S_ISDIR(st.st_mode) : !S_ISREG(st.st_mode)) return 0;
    acl_t acl = acl_get_link_np(path,ACL_TYPE_EXTENDED);
    if (!acl) return errno == ENOENT;
    acl_entry_t entry;
    int empty = acl_get_entry(acl,ACL_FIRST_ENTRY,&entry) != 0;
    acl_free(acl);
    return empty;
}

static CFMutableDictionaryRef query(const char *name) {
    CFMutableDictionaryRef q = CFDictionaryCreateMutable(NULL, 0,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFDictionarySetValue(q,kSecClass,kSecClassGenericPassword);
    CFDictionarySetValue(q,kSecAttrService,CFSTR("dev.ftll"));
    if (name) {
        CFStringRef account = CFStringCreateWithCString(NULL,name,kCFStringEncodingUTF8);
        CFDictionarySetValue(q,kSecAttrAccount,account);
        CFRelease(account);
    }
    return q;
}

int ftll_item_set(const char *name, const unsigned char *p, size_t n) {
    CFMutableDictionaryRef q = query(name);
    CFDataRef d = CFDataCreateWithBytesNoCopy(NULL,p,n,kCFAllocatorNull);
    CFMutableDictionaryRef fields = CFDictionaryCreateMutable(NULL,0,
        &kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
    CFDictionarySetValue(fields,kSecValueData,d);
    OSStatus result = SecItemUpdate(q,fields);
    if (result == errSecItemNotFound) {
        CFDictionarySetValue(q,kSecValueData,d);
        result = SecItemAdd(q,NULL);
    }
    CFRelease(fields);
    CFRelease(d);
    CFRelease(q);
    return result;
}

int ftll_item_delete(const char *name) {
    CFMutableDictionaryRef q = query(name);
    OSStatus result = SecItemDelete(q);
    CFRelease(q);
    return result;
}

// SecItem's authentication UI flag alone does not cover legacy login keychains.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
static int read_item(const char *name, unsigned char *out, size_t cap, size_t *len, bool quiet) {
    CFMutableDictionaryRef q = query(name);
    if (quiet) CFDictionarySetValue(q,kSecUseAuthenticationUI,kSecUseAuthenticationUIFail);
    CFDictionarySetValue(q,kSecReturnData,kCFBooleanTrue);
    CFTypeRef item = NULL;
    OSStatus result = SecItemCopyMatching(q,&item);
    CFRelease(q);
    if (!result) {
        *len = CFDataGetLength(item);
        if (*len <= cap) CFDataGetBytes(item,CFRangeMake(0,*len),out);
        else result = errSecBufferTooSmall;
        CFRelease(item);
    }
    return result;
}

int ftll_item_get(const char *name, unsigned char *out, size_t cap, size_t *len) {
    return read_item(name,out,cap,len,false);
}

int ftll_item_get_quiet(const char *name, unsigned char *out, size_t cap, size_t *len) {
    static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
    pthread_mutex_lock(&lock);
    Boolean allowed;
    OSStatus result = SecKeychainGetUserInteractionAllowed(&allowed);
    if (!result) result = SecKeychainSetUserInteractionAllowed(false);
    if (!result) {
        result = read_item(name,out,cap,len,true);
        SecKeychainSetUserInteractionAllowed(allowed);
    }
    pthread_mutex_unlock(&lock);
    return result;
}
#pragma clang diagnostic pop

int ftll_item_names(unsigned char *out, size_t cap, size_t *len) {
    CFMutableDictionaryRef q = query(NULL);
    CFDictionarySetValue(q,kSecReturnAttributes,kCFBooleanTrue);
    CFDictionarySetValue(q,kSecMatchLimit,kSecMatchLimitAll);
    CFTypeRef a = NULL;
    OSStatus result = SecItemCopyMatching(q,&a);
    CFRelease(q);
    if (result) return result;
    *len = 0;
    for (CFIndex i = 0; i < CFArrayGetCount(a); ++i) {
        CFDictionaryRef entry = CFArrayGetValueAtIndex(a,i);
        CFStringRef name = CFDictionaryGetValue(entry,kSecAttrAccount);
        if (!name) continue;
        if (*len >= cap || !CFStringGetCString(name,(char *)out+*len,cap-*len,kCFStringEncodingUTF8)) {
            result = errSecBufferTooSmall;
            break;
        }
        *len += strlen((char *)out+*len)+1;
    }
    CFRelease(a);
    return result;
}
