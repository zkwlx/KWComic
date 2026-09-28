// 开发小工具：列出某个进程的窗口号（用来给 screencapture -l 截图做视觉检查）。
//
//   clang -framework CoreGraphics -framework CoreFoundation tools/window-id.c -o /tmp/window-id
//   /tmp/window-id comic-library-slint
//
// 只读取 CGWindowList 元数据（窗口号/尺寸），不抓屏内容。

#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    const char *want = argc >= 2 ? argv[1] : NULL;
    CFArrayRef windows = CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID);
    if (windows == NULL) {
        fprintf(stderr, "无法读取窗口列表（可能缺少屏幕录制权限）\n");
        return 1;
    }
    int found = 0;
    CFIndex count = CFArrayGetCount(windows);
    for (CFIndex index = 0; index < count; index++) {
        CFDictionaryRef window = CFArrayGetValueAtIndex(windows, index);
        CFStringRef owner = CFDictionaryGetValue(window, kCGWindowOwnerName);
        if (owner == NULL || CFGetTypeID(owner) != CFStringGetTypeID()) {
            continue;
        }
        char name[256] = {0};
        if (!CFStringGetCString(owner, name, sizeof(name), kCFStringEncodingUTF8)) {
            continue;
        }
        if (want != NULL && strcasecmp(name, want) != 0) {
            continue;
        }
        CFNumberRef number = CFDictionaryGetValue(window, kCGWindowNumber);
        int window_id = 0;
        if (number != NULL) {
            CFNumberGetValue(number, kCFNumberIntType, &window_id);
        }
        CFDictionaryRef bounds = CFDictionaryGetValue(window, kCGWindowBounds);
        double width = 0;
        double height = 0;
        double x = 0;
        double y = 0;
        if (bounds != NULL) {
            CFNumberRef w = CFDictionaryGetValue(bounds, CFSTR("Width"));
            CFNumberRef h = CFDictionaryGetValue(bounds, CFSTR("Height"));
            CFNumberRef bx = CFDictionaryGetValue(bounds, CFSTR("X"));
            CFNumberRef by = CFDictionaryGetValue(bounds, CFSTR("Y"));
            if (w != NULL) {
                CFNumberGetValue(w, kCFNumberDoubleType, &width);
            }
            if (h != NULL) {
                CFNumberGetValue(h, kCFNumberDoubleType, &height);
            }
            if (bx != NULL) {
                CFNumberGetValue(bx, kCFNumberDoubleType, &x);
            }
            if (by != NULL) {
                CFNumberGetValue(by, kCFNumberDoubleType, &y);
            }
        }
        printf("%d %-28s %.0fx%.0f at %.0f,%.0f\n", window_id, name, width, height, x, y);
        found = 1;
    }
    CFRelease(windows);
    if (!found) {
        fprintf(stderr, "没有找到窗口（过滤：%s）\n", want ? want : "*");
        return 1;
    }
    return 0;
}
