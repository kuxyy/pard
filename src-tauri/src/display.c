// WebKitGTK's DisplayVBlankMonitorDRM falls back to a fixed timer if a driver
// exposes the active mode but cannot wait for vblank. See ADR-0002.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdint.h>
#include <string.h>
#include <time.h>
#include <webkit2/webkit2.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

void pard_display_rate(WebKitWebView *view) {
#if WEBKIT_CHECK_VERSION(2, 42, 0)
    WebKitFeatureList *features = webkit_settings_get_all_features();
    for (gsize i = 0; i < webkit_feature_list_get_length(features); ++i) {
        WebKitFeature *feature = webkit_feature_list_get(features, i);
        if (!strcmp(webkit_feature_get_identifier(feature), "PreferPageRenderingUpdatesNear60FPS")) {
            webkit_settings_set_feature_enabled(webkit_web_view_get_settings(view), feature, FALSE);
            break;
        }
    }
    webkit_feature_list_unref(features);
#endif
}

#define SECOND 1000000000LL

// Pixel clock in kHz, including the blanking intervals. Preserve fractional Hz.
int64_t pard_period(unsigned clock_khz, unsigned width, unsigned height) {
    if (!clock_khz || !width || !height)
        return 0;
    return (int64_t)width * height * 1000000 / clock_khz;
}

static int64_t mode_period(int fd, unsigned index) {
    drmModeRes *resources = drmModeGetResources(fd);
    if (!resources)
        return 0;
    drmModeCrtc *crtc = index < (unsigned)resources->count_crtcs
        ? drmModeGetCrtc(fd, resources->crtcs[index]) : NULL;
    drmModeFreeResources(resources);
    if (!crtc)
        return 0;
    drmModeModeInfo mode = crtc->mode;
    int64_t period = crtc->mode_valid ? pard_period(mode.clock, mode.htotal, mode.vtotal) : 0;
    drmModeFreeCrtc(crtc);
    if (mode.flags & DRM_MODE_FLAG_INTERLACE)
        period /= 2;
    if (mode.flags & DRM_MODE_FLAG_DBLSCAN)
        period *= 2;
    if (mode.vscan > 1)
        period *= mode.vscan;
    return period;
}

int pard_output(unsigned type, unsigned sequence) {
    unsigned allowed = DRM_VBLANK_RELATIVE | DRM_VBLANK_SECONDARY | DRM_VBLANK_HIGH_CRTC_MASK;
    if (!(type & DRM_VBLANK_RELATIVE) || (type & ~allowed) || sequence > 1)
        return -1;
    if (type & DRM_VBLANK_SECONDARY)
        return 1;
    return (type & DRM_VBLANK_HIGH_CRTC_MASK) >> DRM_VBLANK_HIGH_CRTC_SHIFT;
}

// WebKit runs one waiting thread per output. Sleep to absolute deadlines so
// scheduler delays don't accumulate, and skip missed frames after a stall.
int64_t pard_deadline(int64_t now, int64_t previous, int64_t period) {
    if (!previous)
        return now + period;
    return previous + ((now - previous) / period + 1) * period;
}

int drmWaitVBlank(int fd, drmVBlank *vblank) {
    int (*native)(int, drmVBlank *) = dlsym(RTLD_NEXT, "drmWaitVBlank");
    if (!native) {
        errno = ENOSYS;
        return -1;
    }
    drmVBlankReq request = vblank->request;
    int result = native(fd, vblank);
    if (result == 0 || errno != EOPNOTSUPP)
        return result;

    // Only WebKit's relative probe (0) and wait (1) ignore the reply data.
    // Never change the contract for GTK, the GL driver or other DRM clients.
    Dl_info caller;
    int index = pard_output(request.type, request.sequence);
    if (index < 0 || !dladdr(__builtin_return_address(0), &caller) ||
        !caller.dli_fname || !strstr(caller.dli_fname, "libwebkit2gtk-"))
        goto unsupported;

    static _Thread_local int output, device;
    static _Thread_local int64_t period, checked, deadline;
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts))
        goto unsupported;
    int64_t now = ts.tv_sec * SECOND + ts.tv_nsec;
    if (!request.sequence || !period || index != output || fd != device || now - checked >= SECOND) {
        int64_t updated = mode_period(fd, index);
        if (!updated)
            goto unsupported;
        if (updated != period || index != output || fd != device)
            deadline = 0;
        period = updated;
        output = index;
        device = fd;
        checked = now;
    }
    if (!request.sequence)
        return 0;
    deadline = pard_deadline(now, deadline, period);
    ts = (struct timespec){ deadline / SECOND, deadline % SECOND };
    int error;
    do {
        error = clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &ts, NULL);
    } while (error == EINTR);
    if (!error)
        return 0;
unsupported:
    errno = EOPNOTSUPP;
    return result;
}
