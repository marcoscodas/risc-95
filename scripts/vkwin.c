/* vkwin.c: open a Wayland window with Vulkan and present frames; prints every result code.
 * Usage: vkwin [mode] [images] [secs].
 * Build: generate xdg-shell-client-protocol.h and xdg-shell.c from xdg-shell.xml with wayland-scanner, then
 * gcc -o vkwin vkwin.c xdg-shell.c -lwayland-client -lvulkan */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>
#define VK_USE_PLATFORM_WAYLAND_KHR
#include <vulkan/vulkan.h>
#include "xdg-shell-client-protocol.h"
static struct wl_compositor *comp; static struct xdg_wm_base *wm; static int conf;
static void ping(void *d, struct xdg_wm_base *b, uint32_t s) { xdg_wm_base_pong(b, s); }
static const struct xdg_wm_base_listener wl = {ping};
static void glob(void *d, struct wl_registry *r, uint32_t n, const char *i, uint32_t v) {
  if (!strcmp(i, "wl_compositor")) comp = wl_registry_bind(r, n, &wl_compositor_interface, 4);
  if (!strcmp(i, "xdg_wm_base")) { wm = wl_registry_bind(r, n, &xdg_wm_base_interface, 1); xdg_wm_base_add_listener(wm, &wl, 0); } }
static void rem(void *d, struct wl_registry *r, uint32_t n) {}
static const struct wl_registry_listener rl = {glob, rem};
static void sc(void *d, struct xdg_surface *x, uint32_t s) { xdg_surface_ack_configure(x, s); conf = 1; }
static const struct xdg_surface_listener sl = {sc};
static void tc(void *d, struct xdg_toplevel *t, int32_t w, int32_t h, struct wl_array *a) {} static void tx(void *d, struct xdg_toplevel *t) {}
static const struct xdg_toplevel_listener tl = {tc, tx};
#define R(x) do { VkResult r_ = (x); printf("%-46.46s %d\n", #x, r_); fflush(stdout); if (r_ < 0) return 1; } while (0)
int main(int c, char **v) {
  VkPresentModeKHR mode = c > 1 ? atoi(v[1]) : 2; uint32_t want = c > 2 ? atoi(v[2]) : 4; int secs = c > 3 ? atoi(v[3]) : 3;
  struct wl_display *d = wl_display_connect(0); struct wl_registry *r = wl_display_get_registry(d); wl_registry_add_listener(r, &rl, 0); wl_display_roundtrip(d);
  struct wl_surface *s = wl_compositor_create_surface(comp); struct xdg_surface *xs = xdg_wm_base_get_xdg_surface(wm, s); xdg_surface_add_listener(xs, &sl, 0);
  struct xdg_toplevel *t = xdg_surface_get_toplevel(xs); xdg_toplevel_add_listener(t, &tl, 0); xdg_toplevel_set_title(t, "vkwin"); xdg_toplevel_set_app_id(t, "vkwin"); wl_surface_commit(s);
  while (!conf) wl_display_dispatch(d);
  const char *ie[] = {"VK_KHR_surface", "VK_KHR_wayland_surface"}, *de[] = {"VK_KHR_swapchain"};
  VkApplicationInfo ai = {.sType = 0, .apiVersion = VK_API_VERSION_1_2}; VkInstanceCreateInfo ici = {.sType = 1, .pApplicationInfo = &ai, .enabledExtensionCount = 2, .ppEnabledExtensionNames = ie};
  VkInstance in; R(vkCreateInstance(&ici, 0, &in)); uint32_t n = 1; VkPhysicalDevice p; vkEnumeratePhysicalDevices(in, &n, &p);
  VkWaylandSurfaceCreateInfoKHR wi = {.sType = VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR, .display = d, .surface = s}; VkSurfaceKHR sf; R(vkCreateWaylandSurfaceKHR(in, &wi, 0, &sf));
  VkBool32 ok; R(vkGetPhysicalDeviceSurfaceSupportKHR(p, 0, sf, &ok));
  VkSurfaceCapabilitiesKHR cap; R(vkGetPhysicalDeviceSurfaceCapabilitiesKHR(p, sf, &cap)); printf("support %d images %u..%u extent %u usage %x alpha %x\n", ok, cap.minImageCount, cap.maxImageCount, cap.currentExtent.width, cap.supportedUsageFlags, cap.supportedCompositeAlpha);
  VkSurfaceFormatKHR f[16]; n = 16; R(vkGetPhysicalDeviceSurfaceFormatsKHR(p, sf, &n, f)); for (uint32_t i = 0; i < n; i++) printf("  format %d space %d\n", f[i].format, f[i].colorSpace);
  VkPresentModeKHR m[8]; uint32_t nm = 8; R(vkGetPhysicalDeviceSurfacePresentModesKHR(p, sf, &nm, m)); for (uint32_t i = 0; i < nm; i++) printf("  mode %d\n", m[i]);
  float pr = 1; VkDeviceQueueCreateInfo q = {.sType = 2, .queueCount = 1, .pQueuePriorities = &pr}; VkDeviceCreateInfo dc = {.sType = 3, .queueCreateInfoCount = 1, .pQueueCreateInfos = &q, .enabledExtensionCount = 1, .ppEnabledExtensionNames = de};
  VkDevice dev; R(vkCreateDevice(p, &dc, 0, &dev)); VkQueue qu; vkGetDeviceQueue(dev, 0, 0, &qu);
  VkSwapchainKHR ch = 0; int got = 0;
  for (uint32_t i = 0; i < n && !got; i++) {
    VkSwapchainCreateInfoKHR ci = {.sType = VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, .surface = sf, .minImageCount = want, .imageFormat = f[i].format, .imageColorSpace = f[i].colorSpace, .imageExtent = {512, 384}, .imageUsage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, .preTransform = 1, .compositeAlpha = cap.supportedCompositeAlpha & 1 ? 1 : cap.supportedCompositeAlpha & 2 ? 2 : 8, .imageArrayLayers = 1, .presentMode = mode, .clipped = 1};
    VkResult e = vkCreateSwapchainKHR(dev, &ci, 0, &ch); printf("vkCreateSwapchainKHR format %d images %u mode %d -> %d (wl error %d)\n", f[i].format, want, mode, e, wl_display_get_error(d)); fflush(stdout); got = !e; }
  if (!got) return 1;
  VkImage im[8]; n = 8; R(vkGetSwapchainImagesKHR(dev, ch, &n, im)); printf("images %u\n", n);
  VkCommandPoolCreateInfo cp = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = 2}; VkCommandPool pool; vkCreateCommandPool(dev, &cp, 0, &pool);
  VkCommandBufferAllocateInfo ca = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .commandBufferCount = 1}; VkCommandBuffer cb; vkAllocateCommandBuffers(dev, &ca, &cb);
  VkSemaphoreCreateInfo si = {.sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO}; VkSemaphore a, b; vkCreateSemaphore(dev, &si, 0, &a); vkCreateSemaphore(dev, &si, 0, &b);
  struct timespec t0, t1; clock_gettime(CLOCK_MONOTONIC, &t0); int frames = 0; double el = 0; VkResult e = 0;
  while (el < secs) {
    uint32_t i; e = vkAcquireNextImageKHR(dev, ch, 2000000000ull, a, 0, &i); if (e < 0 || e == VK_TIMEOUT) { printf("acquire %d after %d frames\n", e, frames); return 1; }
    VkCommandBufferBeginInfo bi = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bi);
    VkImageSubresourceRange rg = {1, 0, 1, 0, 1};
    VkImageMemoryBarrier mb = {.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .newLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, .srcQueueFamilyIndex = ~0u, .dstQueueFamilyIndex = ~0u, .image = im[i], .subresourceRange = rg};
    vkCmdPipelineBarrier(cb, 1, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &mb);
    VkClearColorValue col = {{0.99f, 0.71f, (frames % 60) / 60.f, 1}}; vkCmdClearColorImage(cb, im[i], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &col, 1, &rg);
    mb.srcAccessMask = mb.dstAccessMask; mb.dstAccessMask = 0; mb.oldLayout = mb.newLayout; mb.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR; vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, 0, 0, 0, 1, &mb); vkEndCommandBuffer(cb);
    VkPipelineStageFlags st = VK_PIPELINE_STAGE_TRANSFER_BIT; VkSubmitInfo su = {.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = 1, .pWaitSemaphores = &a, .pWaitDstStageMask = &st, .commandBufferCount = 1, .pCommandBuffers = &cb, .signalSemaphoreCount = 1, .pSignalSemaphores = &b};
    vkQueueSubmit(qu, 1, &su, 0); VkPresentInfoKHR pi = {.sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, .waitSemaphoreCount = 1, .pWaitSemaphores = &b, .swapchainCount = 1, .pSwapchains = &ch, .pImageIndices = &i};
    e = vkQueuePresentKHR(qu, &pi); if (e < 0) { printf("present %d after %d frames\n", e, frames); return 1; } vkQueueWaitIdle(qu); frames++;
    clock_gettime(CLOCK_MONOTONIC, &t1); el = t1.tv_sec - t0.tv_sec + (t1.tv_nsec - t0.tv_nsec) / 1e9; }
  printf("OK %d frames, %.1f fps\n", frames, frames / el); fflush(stdout);
  vkDeviceWaitIdle(dev); vkDestroySemaphore(dev, a, 0); vkDestroySemaphore(dev, b, 0); vkDestroyCommandPool(dev, pool, 0);
  vkDestroySwapchainKHR(dev, ch, 0); vkDestroyDevice(dev, 0); vkDestroySurfaceKHR(in, sf, 0); vkDestroyInstance(in, 0);
  xdg_toplevel_destroy(t); xdg_surface_destroy(xs); wl_surface_destroy(s); wl_display_disconnect(d); puts("closed cleanly");
}