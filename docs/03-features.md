# ماتریس ویژگی‌ها

| ویژگی | Chrome (Blink) | Safari (WebKit) | Firefox (Gecko) | Oriuom |
|---|---|---|---|---|
| پارسر HTML5 استاندارد | ✅ | ✅ | ✅ | فاز ۱ |
| CSS Selectors 4 و :has() | ✅ | ✅ | ✅ | فاز ۱ |
| Flexbox / Grid / Subgrid | ✅ | ✅ | ✅ | فاز ۳ |
| Container Queries | ✅ | ✅ | ✅ | فاز ۳ |
| استایل موازی چندهسته‌ای | جزئی | جزئی | ✅ Stylo | فاز ۳ |
| رندر و ترکیب روی GPU | ✅ Skia/Viz | ✅ CoreAnimation | ✅ WebRender | فاز ۳ |
| اسکرول خارج از نخ اصلی | ✅ | ✅ | ✅ | فاز ۳ |
| HTTP/2 و HTTP/3 | ✅ | ✅ | ✅ | فاز ۲ |
| Preload scanner | ✅ | ✅ | ✅ | فاز ۲ |
| موتور JIT جاوااسکریپت | V8 | JavaScriptCore | SpiderMonkey | فاز ۴ (ادغام) |
| WebAssembly | ✅ | ✅ | ✅ | فاز ۶ |
| Site Isolation | ✅ | ✅ | ✅ Fission | فاز ۵ |
| Sandbox پردازه | ✅ | ✅ | ✅ | فاز ۵ |
| Canvas / WebGL / WebGPU | ✅ | ✅ | ✅ | فاز ۶ |
| Service Worker / PWA | ✅ | ✅ | ✅ | فاز ۶ |
| WebRTC | ✅ | ✅ | ✅ | فاز ۶ |
| DevTools | ✅ | ✅ | ✅ | فاز ۶ |
| تب‌خوابانی (Tab discarding) | ✅ | ✅ | ✅ | فاز ۷ |
| مسدودکننده‌ی ردیاب داخلی | ندارد | ✅ ITP | ✅ ETP | فاز ۷ |
| WebExtensions | ✅ | ✅ | ✅ | فاز ۷ |

## مزیت‌های رقابتی Oriuom
1. **امنیت حافظه‌ی کل هسته** — رقبا میلیون‌ها خط C++ دارند؛ ~۷۰٪ باگ‌های امنیتی Chrome از نوع حافظه‌اند.
2. **رم کمتر برای هر تب** — DOM آرنایی، اتم‌ها، فشرده‌سازی تب پس‌زمینه.
3. **موازی‌سازی از روز اول** — نه اضافه‌شده بعداً.
4. **Rendering افزایشی دقیق** — فقط بخش‌های تغییرکرده دوباره محاسبه می‌شوند.
5. **حالت Lite** — بدون JIT، برای دستگاه‌های ضعیف و امنیت بالاتر.
