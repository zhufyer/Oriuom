# نقشه راه Oriuom

هر فاز یک **معیار پایان (Exit Criteria)** قابل اندازه‌گیری دارد. فاز بعد تا رسیدن به آن شروع نمی‌شود.

## فاز ۰ — پایه‌ها (ماه ۰ تا ۱)
- Cargo workspace، CI (fmt، clippy، test، miri روی crateهای unsafe)
- زیرساخت بنچمارک (criterion) و داشبورد رگرسیون
- آرنا، string interning (`alnilam-base`)
- اتصال Web Platform Tests (WPT) به CI
**پایان:** CI سبز، بنچمارک خودکار روی هر PR.

## فاز ۱ — نمایش متن (ماه ۱ تا ۴)
- توکنایزر HTML5 کامل (state machine طبق WHATWG) + tree builder
- DOM آرنایی با NodeId (بدون Rc/RefCell)
- پارسر CSS (selectors سطح ۴، cascade، specificity، inheritance)
- Layout بلوکی و inline، شکستن خط، فونت با shaping (HarfBuzz/rustybuzz)
- Paint نرم‌افزاری به bitmap
**پایان:** رندر صحیح صفحات ساده (Wikipedia بدون JS)، ۶۰٪ تست‌های WPT پارسر HTML.

## فاز ۲ — شبکه و بارگذاری (ماه ۳ تا ۶)
- HTTP/1.1، HTTP/2، TLS 1.3 (rustls)، سپس HTTP/3 (QUIC)
- کش دیسک و حافظه، Brotli/Zstd/Gzip
- Preload scanner (پیش‌بارگذاری منابع حین پارس)، اولویت‌بندی منابع
- پارس استریمی: رندر قبل از رسیدن کامل HTML
**پایان:** First Contentful Paint زیر ۴۰۰ms روی صفحه‌ی مرجع محلی.

## فاز ۳ — Layout مدرن و GPU (ماه ۵ تا ۹)
- Flexbox، Grid، position، float، overflow، z-index، stacking context
- استایل موازی (rayon) با sharing cache
- Display list → rasterization روی GPU (wgpu: Vulkan / Metal / DX12)
- Compositor روی نخ جدا: اسکرول و انیمیشن ۱۲۰fps بدون نخ اصلی
- تصاویر: PNG، JPEG، WebP، AVIF، GIF؛ decode موازی و lazy
**پایان:** اسکرول روان ۶۰fps+ روی صفحات خبری سنگین، ۷۰٪ WPT CSS.

## فاز ۴ — جاوااسکریپت و DOM API (ماه ۸ تا ۱۴)
- ادغام موتور JS (گزینه‌ها: SpiderMonkey از طریق mozjs، V8 از طریق rusty_v8، یا Boa برای حالت سبک)
- اتصال WebIDL با تولید خودکار binding
- Event loop طبق HTML spec، microtask، timers
- DOM API، Fetch، XHR، Events، MutationObserver، Storage
**پایان:** اجرای صحیح React/Vue TodoMVC، Speedometer قابل اجرا.

## فاز ۵ — معماری چندپردازه و امنیت (ماه ۱۲ تا ۱۸)
- جداسازی پردازه‌ها: Browser / Renderer (هر سایت) / GPU / Network
- Sandbox سیستم‌عامل (seccomp، AppContainer، Seatbelt)
- Site Isolation، CORS، CSP، Same-Origin Policy، Mixed Content
- IPC با حافظه‌ی مشترک و پیام بدون کپی
**پایان:** گذر از تست‌های امنیتی پایه، کرش یک تب کل مرورگر را نمی‌اندازد.

## فاز ۶ — پلتفرم کامل وب (ماه ۱۶ تا ۲۴)
- Canvas 2D، WebGL 2، WebGPU
- Media: `<video>`/`<audio>`، MSE، کدک‌ها
- Service Worker، IndexedDB، WebSocket، WebRTC، WebAssembly
- دسترس‌پذیری (Accessibility tree برای screen readerها)
- DevTools (پروتکل سازگار با CDP)
**پایان:** ۸۵٪+ WPT در دسته‌های کلیدی.

## فاز ۷ — محصول مرورگر Oriuom (ماه ۲۰ تا ۳۰)
- رابط کاربری: تب، بوکمارک، تاریخچه، دانلود، تنظیمات
- همگام‌سازی، افزونه‌ها (WebExtensions)، مسدودکننده‌ی ردیاب داخلی
- تب‌خوابانی هوشمند و فشرده‌سازی حافظه‌ی تب‌های پس‌زمینه
- نسخه‌ی ۱.۰ برای ویندوز، لینوکس، macOS؛ سپس اندروید

## مسیر بحرانی
`html → dom → css/style → layout → paint → compositor` ؛ شبکه و JS به‌صورت موازی پیش می‌روند.
