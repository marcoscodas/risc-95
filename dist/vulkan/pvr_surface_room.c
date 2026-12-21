/*
 * A Vulkan layer that works around a bug in how the PowerVR driver (IMG 24.2) opens Wayland windows.
 *
 * For each window the Vulkan loader makes a small record: a VkIcdSurfaceWayland, some space it
 * leaves uninitialised, and a few numbers of its own (72 bytes in loader 1.3.290). The driver takes
 * it for its own, larger record. So it
 *   - reads old memory as its "display" field, and crashes unless that happens to be zero;
 *   - writes up to 160 bytes past the end, which corrupts the program's heap.
 *
 * This layer gives the program a handle to a copy with the unset space cleared and zeroed room
 * behind it, and hands the loader its untouched record back when the surface is destroyed.
 */
#include <malloc.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#define VK_USE_PLATFORM_WAYLAND_KHR
#include <vulkan/vk_layer.h>
#include <vulkan/vulkan.h>
#include <vulkan/vk_icd.h>

#define EXPORT __attribute__((visibility("default")))
#define ROOM 1024
/* The loader keeps every platform's surface in one union; the display one is the largest. */
#define UNION_SIZE sizeof(VkIcdSurfaceDisplay)

struct instance {
    void *key; /* the loader's dispatch table: the same for an instance and its devices' parents */
    VkInstance handle;
    PFN_vkGetInstanceProcAddr next;
    struct instance *link;
};

struct surface {
    void *copy;
    VkSurfaceKHR original;
    struct surface *link;
};

_Static_assert(UNION_SIZE > sizeof(VkIcdSurfaceWayland), "unexpected surface layout");

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static struct instance *instances;
static struct surface *surfaces;

static void *key_of(void *dispatchable) { return *(void **)dispatchable; }

static PFN_vkVoidFunction next_proc(VkInstance in, const char *name) {
    PFN_vkGetInstanceProcAddr next = NULL;
    VkInstance handle = in;
    pthread_mutex_lock(&lock);
    for (struct instance *i = instances; i; i = i->link)
        if (i->key == key_of(in)) next = i->next, handle = i->handle;
    pthread_mutex_unlock(&lock);
    return next ? next(handle, name) : NULL;
}

static VKAPI_ATTR VkResult VKAPI_CALL create_instance(const VkInstanceCreateInfo *info, const VkAllocationCallbacks *alloc, VkInstance *out) {
    VkLayerInstanceCreateInfo *chain = (VkLayerInstanceCreateInfo *)info->pNext;
    while (chain && !(chain->sType == VK_STRUCTURE_TYPE_LOADER_INSTANCE_CREATE_INFO && chain->function == VK_LAYER_LINK_INFO))
        chain = (VkLayerInstanceCreateInfo *)chain->pNext;
    if (!chain) return VK_ERROR_INITIALIZATION_FAILED;
    PFN_vkGetInstanceProcAddr next = chain->u.pLayerInfo->pfnNextGetInstanceProcAddr;
    chain->u.pLayerInfo = chain->u.pLayerInfo->pNext;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)next(NULL, "vkCreateInstance");
    struct instance *i = calloc(1, sizeof *i);
    if (!create || !i) { free(i); return VK_ERROR_INITIALIZATION_FAILED; }
    VkResult r = create(info, alloc, out);
    if (r != VK_SUCCESS) { free(i); return r; }
    *i = (struct instance){key_of(*out), *out, next, NULL};
    pthread_mutex_lock(&lock);
    i->link = instances;
    instances = i;
    pthread_mutex_unlock(&lock);
    return r;
}

static VKAPI_ATTR void VKAPI_CALL destroy_instance(VkInstance in, const VkAllocationCallbacks *alloc) {
    if (!in) return;
    PFN_vkDestroyInstance destroy = (PFN_vkDestroyInstance)next_proc(in, "vkDestroyInstance");
    pthread_mutex_lock(&lock);
    for (struct instance **p = &instances; *p; p = &(*p)->link)
        if ((*p)->key == key_of(in)) {
            struct instance *dead = *p;
            *p = dead->link;
            free(dead);
            break;
        }
    pthread_mutex_unlock(&lock);
    if (destroy) destroy(in, alloc);
}

static VKAPI_ATTR VkResult VKAPI_CALL create_wayland_surface(VkInstance in, const VkWaylandSurfaceCreateInfoKHR *info, const VkAllocationCallbacks *alloc, VkSurfaceKHR *out) {
    PFN_vkCreateWaylandSurfaceKHR create = (PFN_vkCreateWaylandSurfaceKHR)next_proc(in, "vkCreateWaylandSurfaceKHR");
    if (!create) return VK_ERROR_EXTENSION_NOT_PRESENT;
    VkResult r = create(in, info, alloc, out);
    if (r != VK_SUCCESS) return r;
    size_t used = malloc_usable_size((void *)(uintptr_t)*out);
    struct surface *s = malloc(sizeof *s);
    void *copy = calloc(1, used + ROOM);
    if (!s || !copy) { free(s); free(copy); return r; }
    memcpy(copy, (void *)(uintptr_t)*out, used);
    memset((char *)copy + sizeof(VkIcdSurfaceWayland), 0, UNION_SIZE - sizeof(VkIcdSurfaceWayland));
    *s = (struct surface){copy, *out, NULL};
    pthread_mutex_lock(&lock);
    s->link = surfaces;
    surfaces = s;
    pthread_mutex_unlock(&lock);
    *out = (VkSurfaceKHR)(uintptr_t)copy;
    return r;
}

static VKAPI_ATTR void VKAPI_CALL destroy_surface(VkInstance in, VkSurfaceKHR surface, const VkAllocationCallbacks *alloc) {
    PFN_vkDestroySurfaceKHR destroy = (PFN_vkDestroySurfaceKHR)next_proc(in, "vkDestroySurfaceKHR");
    void *copy = NULL;
    pthread_mutex_lock(&lock);
    for (struct surface **p = &surfaces; *p; p = &(*p)->link)
        if ((*p)->copy == (void *)(uintptr_t)surface) {
            struct surface *dead = *p;
            copy = dead->copy;
            surface = dead->original;
            *p = dead->link;
            free(dead);
            break;
        }
    pthread_mutex_unlock(&lock);
    if (destroy) destroy(in, surface, alloc);
    free(copy);
}

EXPORT VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL risc95_GetInstanceProcAddr(VkInstance in, const char *name) {
    static const struct { const char *name; PFN_vkVoidFunction f; } ours[] = {
        {"vkGetInstanceProcAddr", (PFN_vkVoidFunction)risc95_GetInstanceProcAddr},
        {"vkCreateInstance", (PFN_vkVoidFunction)create_instance},
        {"vkDestroyInstance", (PFN_vkVoidFunction)destroy_instance},
        {"vkCreateWaylandSurfaceKHR", (PFN_vkVoidFunction)create_wayland_surface},
        {"vkDestroySurfaceKHR", (PFN_vkVoidFunction)destroy_surface},
    };
    for (size_t i = 0; i < sizeof ours / sizeof *ours; i++)
        if (!strcmp(name, ours[i].name)) {
            /* only offer an extension's function when the layers below have it */
            int ext = i >= 3;
            return ext && in && !next_proc(in, name) ? NULL : ours[i].f;
        }
    return in ? next_proc(in, name) : NULL;
}

EXPORT VKAPI_ATTR VkResult VKAPI_CALL vkNegotiateLoaderLayerInterfaceVersion(VkNegotiateLayerInterface *v) {
    if (v->loaderLayerInterfaceVersion > 2) v->loaderLayerInterfaceVersion = 2;
    v->pfnGetInstanceProcAddr = risc95_GetInstanceProcAddr;
    v->pfnGetDeviceProcAddr = NULL;
    v->pfnGetPhysicalDeviceProcAddr = NULL;
    return VK_SUCCESS;
}