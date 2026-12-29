// Blood cannot import Security.framework's CFStringRef constants as extern service functions.
#include <Security/Security.h>
#include <string.h>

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

int ftll_item_get(const char *name, unsigned char *out, size_t cap, size_t *len) {
    CFMutableDictionaryRef q = query(name);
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
