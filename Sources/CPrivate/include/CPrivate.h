// Declarations of the private IOReport and IOHID APIs that Sensors uses. Everything public
// (IOKit registry, CoreFoundation) comes from the SDK headers. The CF types are declared as
// bridged so Swift imports them as ARC-managed classes, and each function says whether its result
// is retained (the create/copy rule) or borrowed from its argument.
#pragma once

#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>

CF_IMPLICIT_BRIDGING_ENABLED
CF_ASSUME_NONNULL_BEGIN

// MARK: IOHIDEventSystemClient (libIOKit)

typedef struct CF_BRIDGED_TYPE(id) __IOHIDEventSystemClient *IOHIDEventSystemClientRef;
typedef struct CF_BRIDGED_TYPE(id) __IOHIDServiceClient *IOHIDServiceClientRef;
typedef struct CF_BRIDGED_TYPE(id) __IOHIDEvent *IOHIDEventRef;

IOHIDEventSystemClientRef _Nullable IOHIDEventSystemClientCreate(CFAllocatorRef _Nullable allocator)
    CF_RETURNS_RETAINED;
int32_t IOHIDEventSystemClientSetMatching(IOHIDEventSystemClientRef client, CFDictionaryRef matching);
CFArrayRef _Nullable IOHIDEventSystemClientCopyServices(IOHIDEventSystemClientRef client)
    CF_RETURNS_RETAINED;
CFTypeRef _Nullable IOHIDServiceClientCopyProperty(IOHIDServiceClientRef service, CFStringRef key)
    CF_RETURNS_RETAINED;
IOHIDEventRef _Nullable IOHIDServiceClientCopyEvent(IOHIDServiceClientRef service, int64_t type,
                                                    int32_t options, int64_t timestamp)
    CF_RETURNS_RETAINED;
double IOHIDEventGetFloatValue(IOHIDEventRef event, int32_t field);

// MARK: IOReport (libIOReport)

typedef struct CF_BRIDGED_TYPE(id) __IOReportSubscription *IOReportSubscriptionRef;

CFMutableDictionaryRef _Nullable IOReportCopyChannelsInGroup(CFStringRef group,
                                                             CFStringRef _Nullable subgroup,
                                                             uint64_t a, uint64_t b, uint64_t c)
    CF_RETURNS_RETAINED;
IOReportSubscriptionRef _Nullable IOReportCreateSubscription(
    void *_Nullable allocator, CFMutableDictionaryRef desired,
    CFMutableDictionaryRef _Nullable *_Nullable CF_RETURNS_RETAINED subscribed, uint64_t flags,
    CFTypeRef _Nullable options) CF_RETURNS_RETAINED;
CFDictionaryRef _Nullable IOReportCreateSamples(IOReportSubscriptionRef subscription,
                                                CFMutableDictionaryRef _Nullable subscribed,
                                                CFTypeRef _Nullable options) CF_RETURNS_RETAINED;
uint64_t IOReportChannelGetChannelID(CFDictionaryRef channel);
CFStringRef _Nullable IOReportChannelGetChannelName(CFDictionaryRef channel)
    CF_RETURNS_NOT_RETAINED;
int32_t IOReportStateGetCount(CFDictionaryRef channel);
CFStringRef _Nullable IOReportStateGetNameForIndex(CFDictionaryRef channel, int32_t index)
    CF_RETURNS_NOT_RETAINED;
int64_t IOReportStateGetResidency(CFDictionaryRef channel, int32_t index);

CF_ASSUME_NONNULL_END
CF_IMPLICIT_BRIDGING_DISABLED
