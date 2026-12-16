# اسپرینت‌ها: ۰ تا ۳ (انجام‌شده) و برنامه‌ی ۴

## اسپرینت ۰ (دو هفته)

- [x] ساخت Cargo workspace و اسکلت crateها
- [x] اسناد هویت، نقشه راه، معماری، ویژگی‌ها، بودجه
- [x] نسخه‌ی اول توکنایزر HTML و DOM آرنایی با تست
- [x] CI در GitHub Actions (fmt، clippy، test) — در اسپرینت ۲ انجام شد
- [x] بنچمارک داخلی (`oriuom-shell --bench`) — criterion بعداً
- [x] اتصال زیرمجموعه‌ی html5lib-tests — در اسپرینت ۲ انجام شد
- [ ] RFC-0001: مدل حافظه‌ی DOM

## اسپرینت ۱ — پایپ‌لاین کامل Alnilam ✅
- [x] نام‌گذاری موتور: Alnilam، crateها به `alnilam-*` تغییر نام یافتند
- [x] توکنایزر HTML ماشین‌حالت (Iterator استریمی، صفات با کوتیشن، RAWTEXT/RCDATA، entityها)
- [x] Tree builder: html/head/body ضمنی، بستن خودکار p/li/dt/dd/option، void elements، quirks
- [x] پارسر CSS: قوانین، selector نوع/کلاس/id/descendant/child، specificity، `!important`، shorthandها، رنگ‌ها و واحدها
- [x] Style: cascade کامل (UA < author < inline < important)، ارث‌بری، em/rem/%، رد کردن زیردرخت display:none
- [x] Layout: block flow، margin:auto برای وسط‌چین، margin collapse بین خواهرها، شکستن خط، text-align
- [x] Paint: display list، rasterizer موازی نواری روی همه‌ی هسته‌ها، فونت واقعی (fontdue)، خروجی PNG
- [x] ۱۹ تست واحد سبز

### اندازه‌گیری (release، سندباکس)
- صفحه‌ی نمونه: کل پایپ‌لاین ~۱.۹ms (parse ۴۸µs، style ۱۲۶µs، layout ۳۵µs، raster ۱.۷ms)
- بنچ ۲.۳MB / ۱۸۰هزار گره: parse ~۷۸ MB/s، style ~۲۱ms، layout ~۲۷ms

## اسپرینت ۲ — متن فارسی، inline و تصاویر ✅
- [x] شکل‌دهی متن با rustybuzz در crate تازه‌ی `alnilam-text`: اتصال حروف فارسی/عربی، نیم‌فاصله (ZWNJ)، لیگچر و kerning
- [x] فونت Vazirmatn (مجوز OFL) در `assets/fonts` و جاسازی‌شده در باینری؛ fallback خودکار هر واژه: DejaVu برای لاتین، Vazirmatn برای خط عربی
- [x] الگوریتم دوجهتی یونیکد (UAX #9) با `unicode-bidi` + بازچینی L2 در هر خط؛ شکستن واژه‌های چندجهتی (مثل «Rust،») به runهای bidi
- [x] `direction: rtl` و `dir="rtl"` (با selector صفت در UA)، `text-align: start/end`، چیدمان بلوک‌های با عرض ثابت از راست
- [x] `inline-block` با عرض shrink-to-fit و هم‌ترازی روی خط پایه
- [x] padding / border / background برای عناصر inline، با شکسته‌شدن جعبه روی چند خط و پشتیبانی RTL
- [x] selectorها: `:hover` (پرچم وضعیت در `StyleEngine`/`--hover`)، `:first-child`، `:last-child`، `:only-child`، `:nth-child(an+b|odd|even)`، `:root`
- [x] selectorهای صفت: `[a]`، `[a=b]`، `[a~=b]`، `[a|=b]`، `[a^=b]`، `[a$=b]`، `[a*=b]` (با رشته‌های کوتیشن‌دار و ویرگول درون براکت)
- [x] `@media` با `width`/`min-width`/`max-width`/`min-height`/`max-height`/`prefers-color-scheme`، `not`/`only`/`and`/فهرست ویرگولی؛ ارزیابی یک‌باره در هر pass
- [x] collapse margin والد–فرزند (بالا و پایین)، مجموعه‌ی مثبت/منفی طبق CSS 2.1 §8.3.1؛ root و inline-block مرز collapse هستند
- [x] `min-width`/`max-width`/`min-height`/`max-height` و عرض درصدی
- [x] `<img>` با decode موازی (rayon) در crate تازه‌ی `alnilam-image`: PNG (`png`) و JPEG (`jpeg-decoder`)، تشخیص قالب از magic bytes، سقف پیکسل، `data:` URL
- [x] اندازه‌ی ذاتی، صفات `width`/`height`، حفظ نسبت ابعاد، `max-width`؛ رسم با فیلتر bilinear و آلفا
- [x] پس‌زمینه‌ی html/body به کل بوم منتقل می‌شود
- [x] هارنس html5lib-tests برای توکنایزر (۱۰ فایل، ۲۴۸۸ تست در حالت Data): **۱۴۶۷ قبول (۵۹٫۰٪)**؛ baseline به‌صورت ratchet در تست قفل شده
- [x] رفع باگ: decode موجودیت‌ها روی متن چندبایتی panic می‌کرد (برش وسط کاراکتر)؛ نگاشت Windows-1252 برای `&#128;`–`&#159;`
- [x] CI در `.github/workflows/ci.yml`: fmt، clippy با `-D warnings`، test روی لینوکس/مک/ویندوز، رندر نمونه‌ها و بنچ
- [x] `examples/rtl.html` (متن فارسی + همه‌ی ویژگی‌های تازه) و پرچم‌های shell: `--dark`، `--hover ID`، `--height`
- [x] **۴۳ تست سبز** (۴۲ تست واحد + ۱ هارنس html5lib با ۲۴۸۸ مورد)، clippy بدون هشدار، بدون `unwrap` در مسیرهای production

### اندازه‌گیری (release، سندباکس ۲ هسته‌ای aarch64)
- `examples/rtl.html` (۹۰۰px، ۳ تصویر): کل ~۹–۱۴ms (parse ۱۴۶µs، تصاویر ۳ms، style ۳۳۹µs، layout ۱٫۴ms، raster ۴٫۳ms)
- `examples/hello.html`: کل ~۲٫۴ms (parse ۵۵µs، style ۱۶۸µs، layout ۱۰۹µs، raster ۱٫۸ms)
- بنچ لاتین ۲٫۳MB / ۱۸۰هزار گره: parse ~۷۳–۸۴ MB/s، style ~۳۸–۴۱ms، layout ~۳۹–۴۵ms
- بنچ فارسی ۱٫۰MB / ۴۵هزار گره / ۱۰۵هزار fragment (shaping + bidi روی هر واژه): parse ~۱۲۰ MB/s، style ~۹ms، layout ~۴۲ms
- کش advance شکل‌دهی، layout فارسی را از ~۴۷۵ms به ~۴۲ms رساند (۱۱×)
- ⚠️ style و layout لاتین نسبت به اسپرینت ۱ (۲۱ms / ۲۷ms) کندتر شده‌اند (selectorهای غنی‌تر و مدل item در inline)؛ بهینه‌سازی در اسپرینت ۳

### باقی‌مانده / محدودیت‌های شناخته‌شده
- مارکر فهرست (`list-style`)، `white-space`، `vertical-align`، margin افقی عناصر inline، border جداگانه برای هر ضلع
- bidi: isolateها (`unicode-bidi: isolate`، `<bdi>`) و mirroring دستی پرانتزها در runهای چندتکه پیاده نشده‌اند
- combinatorهای خواهری (`+`، `~`) و pseudo-elementها (`::before`) هنوز پشتیبانی نمی‌شوند (selector حذف می‌شود)
- html5lib: حالت‌های اولیه‌ی RAWTEXT/RCDATA/PLAINTEXT، public/system در DOCTYPE، و جدول کامل named entityها (فقط زیرمجموعه)
- تصاویر شبکه‌ای (http/https) تا آماده‌شدن `alnilam-net` بارگذاری نمی‌شوند

## اسپرینت ۳ — شبکه و بارگذاری (فاز ۲) + CSS صفحات واقعی، Flexbox و float ✅

موتور حالا صفحه را **خودش از شبکه می‌گیرد**: `oriuom-shell https://fa.wikipedia.org/wiki/…` HTML را دانلود می‌کند، stylesheetهای خارجی و تصاویر را موازی می‌گیرد و صفحه‌ی کامل و استایل‌دار را رندر می‌کند.

### ۱. `alnilam-net` — کلاینت HTTP/1.1 ✅
- [x] کلاینت مسدودکننده (blocking) روی `std::net`، بدون runtime ناهمگام؛ `fetch_many` برای دریافت موازی روی چند نخ کارگر
- [x] TLS 1.2/1.3 با rustls (provider: *ring*) + ریشه‌های Mozilla از `webpki-roots`؛ ALPN `http/1.1`؛ `SSL_CERT_FILE` برای CAهای اضافه
- [x] keep-alive و pool اتصال برای هر origin، `Content-Length`، `chunked` (با extension و trailer)، بدنه تا EOF، `1xx`
- [x] redirect (301/302/303/307/308، حداکثر ۱۰، حل `Location` نسبی)
- [x] رمزگشایی `Content-Encoding`: gzip، deflate (zlib و خام)، br
- [x] کش حافظه‌ی مشترک بین نخ‌ها (GET، 200، بدون `no-store`)
- [x] timeout اتصال/خواندن، سقف اندازه‌ی بدنه
- [x] پروکسی از متغیرهای محیطی (`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY`/`NO_PROXY`) با Basic auth و تونل `CONNECT` (سندباکس فقط از طریق پروکسی به اینترنت دسترسی دارد)
- [x] تشخیص charset با `encoding_rs`: BOM ← `Content-Type` ← prescan `<meta charset>` ← UTF-8؛ برای CSS: BOM ← Content-Type ← `@charset`
- [x] `file://` برای یکسان‌بودن مسیر محلی و شبکه؛ مثال `cargo run -p alnilam-net --example fetch -- URL`
- [x] ۵ تست با سرور HTTP محلی (redirect، chunked، keep-alive، کش، gzip، موازی، charset، deflate/br، پارس پروکسی)
- [ ] HTTP/2 (به اسپرینت بعد)

### ۲. بارگذاری مستقیم URL در `oriuom-shell` ✅
- [x] `oriuom-shell <URL|فایل> out.png --width 900`؛ حل URLهای نسبی با crate `url`، پشتیبانی `<base href>`
- [x] `<link rel=stylesheet>` (بدون `alternate`، با رعایت `media`) و `<style>` به ترتیب سند؛ `@import` تا عمق ۴ (با media)
- [x] تصاویر `<img>` از شبکه، دریافت موازی (۸ نخ) + decode موازی (rayon)؛ گزارش خطای هر منبع (مثلاً SVG پشتیبانی نمی‌شود)
- [x] گزارش زمان‌ها: شبکه‌ی HTML، parse، انتظار شبکه برای زیرمنابع، پارس CSS، decode تصویر، style، layout، display list، raster

### ۳. Preload scanner و پارس استریمی — بخشی ✅
- [x] Preload scanner: یک گذر سبک توکنایزر روی HTML خام، `<base>`/`<link rel=stylesheet>`/`<img>` را پیدا می‌کند و دریافت آن‌ها **هم‌زمان با ساخت DOM** روی نخ‌های جدا شروع می‌شود
- [ ] پارس استریمی واقعی (توکنایز chunk به chunk حین دانلود و شروع preload پیش از پایان دانلود HTML) — انجام نشد؛ اولویت به CSS صفحات واقعی داده شد. به اسپرینت ۴ منتقل شد

### ۴. CSS لازم برای صفحات واقعی ✅
- [x] پارسر مقاوم برای CSS فشرده‌ی واقعی: کامنت و رشته محترم، تفکیک `;` فقط در سطح بالا (مثلاً `url(data:…;base64,…)`)، at-ruleهای ناشناخته (`@font-face`، `@keyframes`، `@counter-style`…) بی‌خطر رد می‌شوند
- [x] `@supports` (ارزیابی بر اساس ویژگی‌های پیاده‌شده، `not`/`and`/`or`/`selector()`)، `@layer` (مسطح)، `@import`، media range syntax (`width >= 600px`) و `hover`/`pointer`/`prefers-reduced-motion`
- [x] selectorها: combinatorهای خواهری `+` و `~`، `:not()`/`:is()`/`:where()` با compoundها، `:nth-last-child`، `:first/last/only-of-type`، `:nth-of-type`، `:empty`، `:link`؛ حالت‌های پویا (`:focus`، `:checked`…) هرگز match نمی‌شوند؛ escapeهای CSS در شناسه‌ها
- [x] متغیرهای CSS: `--x` ارثی (Arc مشترک)، `var()` با fallback و تودرتو، جایگزینی پیش از گسترش shorthand
- [x] مقادیر: `calc()` خطی (px/em/rem/%/vw/vh)، `min()`/`max()`/`clamp()` تقریبی، `rgb()`/`hsl()` با نحو فاصله‌دار و آلفا، `#rgba`، `light-dark()`، vw/vh/ex/ch/pt/cm/mm/in
- [x] list-style: `disc`/`circle`/`square`/`decimal`/`decimal-leading-zero`/alpha/roman/`persian`/`arabic-indic`؛ مارکر بیرون از جعبه، سمت راست در RTL؛ `<ol start>` و `<li value>`
- [x] `white-space`: `normal`/`nowrap`/`pre`/`pre-wrap`/`pre-line` (حذف newline اول `<pre>`)؛ فونت monospace (DejaVu Sans Mono) برای `code`/`pre`
- [x] `display:none` از stylesheetهای واقعی، `visibility`، `opacity:0`، الگوی visually-hidden (`clip`)، پس‌زمینه‌ی آیکن‌های `mask-image` حذف می‌شود
- [x] `vertical-align`: baseline/middle/top/bottom/text-top/text-bottom/sub/super/طول؛ sub/sup روی متن داخل با ارث shift
- [x] border جداگانه برای هر ضلع (عرض/سبک/رنگ، `currentColor`، `border-style:none` ⇒ عرض ۰)، `border-inline-*`، margin/padding منطقی (`*-inline-start/end`)
- [x] `box-sizing`، `position: relative` (جابه‌جایی)، `absolute`/`fixed` (خارج از جریان کنار موقعیت ایستا)، `overflow:hidden` با clip در rasterizer، `text-decoration: underline`
- [x] **Flexbox**: row/column (+reverse)، `flex-wrap`، `justify-content` (همه‌ی مقادیر)، `align-items`/`align-self` (stretch/start/end/center)، `flex-grow`/`flex-shrink`/`flex-basis` و shorthand `flex`، `gap`، `order`، margin خودکار، RTL، آیتم متنی بی‌نام، blockification آیتم‌ها
- [x] **جدول‌ها** (افزوده): عرض ستون از max-content، `colspan`، `border-spacing`/`border-collapse`، پس‌زمینه‌ی ردیف، هم‌ترازی عمودی سلول، `caption-side`، محتوای بی‌نام (مثل `figure{display:table}` ویکی‌پدیا)
- [x] **float** (پایه، افزوده؛ برنامه‌ی فاز ۳): جای‌گیری چپ/راست، کوتاه‌شدن line boxها کنار float، `clear`، BFC (float را در بر می‌گیرد و کنار آن می‌نشیند)، ترتیب رسم طبق Appendix E
- [x] شکستن خط: عرض بخش‌های بدون فرصت شکست (مثل «باشد.[۱۴]» با `<sup>`) و قاعده‌ی white-space فاصله‌ی بین عناصر nowrap (navboxها)

### ۵. bidi و پرانتزهای جفت ✅
- [x] بررسی شد: سطح پرانتزها با قاعده‌ی N0 (`unicode-bidi`) درست حل می‌شود و rustybuzz در runهای RTL آینه‌سازی (L4) را انجام می‌دهد؛ رندر «دکمه (hover)» و «Chef Software (وب سایت رسمی)» با بررسی پیکسل تأیید شد
- [x] تست رگرسیون برای پرانتز در پاراگراف RTL و LTR؛ خطای واقعی دیده‌شده (سرریز «…باشد.[۱۴]» از لبه‌ی چپ) با محاسبه‌ی عرض بخش بی‌شکست رفع شد

### ۶. سقف ارتفاع خروجی ✅
- [x] سقف ثابت ۸۰۰۰px حذف شد: PNG کل صفحه را تا `--max-height` (پیش‌فرض ۳۰۰۰۰) و حداکثر ۶۰۰۰۰ پیکسل پوشش می‌دهد؛ `--height` فقط ارتفاع viewport (media/vh) است

### ۷. بازگشت کارایی لاتین ✅
- [x] **ایندکس قوانین**: هر selector زیر کلید compound سمت راست (id → class → tag → universal) ثبت می‌شود؛ hasher از نوع Fx
- [x] **فیلتر Bloom اجداد** (۲۵۶ بیت) برای رد سریع selectorهای descendant/child — style ویکی‌پدیای انگلیسی از ~۸۱ms به ~۲۳ms
- [x] گره‌های متنی دیگر ComputedStyle جدا ندارند (به اسلات والد اشاره می‌کنند)؛ `StyleMap` چگال شد
- [x] layout: بافر item و scratchهای قابل استفاده‌ی مجدد، line breaking با بازه، رشته‌ی مشترک `SharedStr` (یک تخصیص برای هر پاراگراف به‌جای هر واژه؛ display list فقط refcount را بالا می‌برد)، مسیر سریع ASCII در انتخاب فونت
- [x] نتیجه روی بنچ لاتین: style ~۴۰ → **~۲۱ms**، layout ~۴۸ → **~۲۵–۲۸ms**، display list ~۱۱ → **~۳.۵ms**

### کیفیت
- [x] **۶۳ تست سبز** (۶۲ تست واحد + هارنس html5lib با ۲۴۸۸ مورد)، `cargo fmt --check` و `clippy --all-targets -D warnings` تمیز، بدون `unwrap`/`expect` در مسیرهای production، `forbid(unsafe_code)` در همه‌ی crateها

### اندازه‌گیری (release، سندباکس ۲ هسته‌ای aarch64، شبکه از طریق پروکسی، عرض ۹۰۰px)
| صفحه | گره | شبکه HTML | parse | انتظار زیرمنابع | CSS | style | layout | raster | ارتفاع |
|---|---|---|---|---|---|---|---|---|---|
| fa.wikipedia «راست» | ۵۵۶۰ | ~۷۷۵ms | ~۴ms | ~۱٫۰۷s (۲ CSS، ۸ تصویر) | ~۸ms | ~۹ms | ~۹ms | ~۳۱ms | ۸۷۶۴px |
| en.wikipedia «Rust» | ۱۹۴۰۳ | ~۸۹۵ms | ~۱۰ms | ~۱٫۶s (۲ CSS، ۲۹ تصویر) | ~۶ms | ~۲۳ms | ~۵ms | ~۱۰۵ms | ۳۵۶۶۹px |
| example.com | ۱۵ | ~۶۲۰ms | ۰٫۰۳ms | — | — | ۰٫۵ms | ۰٫۰۲ms | ۱ms | ۳۵۸px |

- `--bench` لاتین (۲٫۳MB، ۱۸۰هزار گره، best of 3): parse ~۲۳ms، **style ~۲۱٫۶ms، layout ~۲۵–۲۸ms**، display list ~۳٫۴ms
- `--bench` فارسی (۱٫۰MB، ۴۵هزار گره): parse ~۶٫۶ms، style ~۶٫۲ms، layout ~۴۲ms، display list ~۱٫۳ms
- زمان کل صفحه‌های ویکی‌پدیا عمدتاً شبکه است (RTT پروکسی)؛ موتور (parse+css+style+layout+raster) زیر ۶۵ms برای fa و زیر ۱۵۰ms برای en

### محدودیت‌های شناخته‌شده
- SVG (لوگوها، آیکن‌ها)، WebP/AVIF/GIF و `srcset` پشتیبانی نمی‌شوند؛ `background-image` رسم نمی‌شود
- `position: absolute` نسبت به جعبه‌ی والد تقریب زده می‌شود (نه نزدیک‌ترین جد positioned)؛ z-index و stacking context نداریم
- Grid به block تبدیل می‌شود؛ `rowspan`، طرح جدول min-content و `table-layout: fixed` نداریم
- فونت italic و `font-family` دلخواه نداریم (فقط sans/mono)؛ `text-align: justify` به start
- `::before`/`::after` و CSS nesting پشتیبانی نمی‌شوند (selector یا بلوک رد می‌شود)
- پارس استریمی و HTTP/2 انجام نشده

## اسپرینت ۴ — تصاویر SVG/WebP، positioning و z-index، ::before/::after و ایتالیک ✅ (نسخه‌ی ۰٫۴٫۰)

### ۱. SVG، WebP و srcset ✅
- [x] **SVG پایه** با resvg/usvg و tiny-skia (بدون متن و منابع خارجی): هم `<img src=*.svg>` و هم `<svg>` درون صفحه؛ رسم با چگالی ۲× و اندازه‌ی ذاتی جدا از اندازه‌ی پیکسلی؛ سقف ۲۰۴۸ پیکسل برای هر ضلع
- [x] بازگرداندن حروف بزرگ/کوچک نام‌های SVG پس از پارس HTML (`viewBox`، `linearGradient`، `clipPath`…) و افزودن `xmlns`
- [x] **WebP** (lossy/lossless، با آلفا) با crate `image-webp`؛ تشخیص قالب از روی امضای فایل (`RIFF…WEBP`)
- [x] **`srcset`/`sizes`**: توصیف‌گرهای `x` و `w`، شرط‌های `max-width`/`min-width`؛ لوگوی SVG سایت rust-lang و ویکی‌پدیا اکنون دیده می‌شوند

### ۲. positioning و stacking ✅
- [x] containing block درست: padding box نزدیک‌ترین جد positioned؛ `fixed` نسبت به viewport؛ `right`/`bottom` و درصد در `top`
- [x] **`z-index` و ترتیب رسم** (ساده‌شده‌ی Appendix E): لایه‌های منفی زیر محتوای عادی، بقیه رویش، به ترتیب `z-index` و سپس ترتیب درخت؛ clip ناشی از `overflow` حفظ می‌شود
- [x] floatهای داخل جعبه‌ی positioned در لایه‌ی همان جعبه می‌مانند (رفع ناپدید شدن infobox ویکی‌پدیای انگلیسی)
- [ ] `sticky` واقعی (فعلاً مثل relative)؛ stacking context برای `opacity`/`transform`

### ۳. ::before / ::after و ایتالیک ✅
- [x] عناصر تولیدی `::before`/`::after` (و نحو قدیمی `:before`) با `content` رشته‌ای، `open-quote`/`close-quote` و escapeهای CSS مثل `"\201C"`؛ نویسه‌های Private Use (فونت آیکن) حذف می‌شوند تا مربع خالی رسم نشود
- [x] عناصر تولیدی در `:first-child`/`:nth-*` و combinatorهای خواهری دیده نمی‌شوند
- [x] **ایتالیک**: `font-style: italic|oblique` و ایتالیک پیش‌فرض `em`/`i`/`cite`؛ چون وزیرمتن نسخه‌ی ایتالیک ندارد، شیب مصنوعی ۱۲ درجه با تقسیم زیرپیکسلی پوشش رسم می‌شود

### ۴. CSS Grid ⏭
- [ ] انجام نشد (محدودیت زمان این اسپرینت) — به اسپرینت ۵ منتقل شد

### ۵. پارس استریمی ⏭
- [ ] انجام نشد — به اسپرینت ۵ منتقل شد

**نتیجه:** ۷۲ تست (۹ تست تازه)، clippy و fmt تمیز، بدون `unsafe` و بدون `unwrap` در کد اصلی. زمان موتور برای مقاله‌ی ویکی‌پدیای انگلیسی (۲۱ هزار گره) حدود ۹۵ms (style ~۵۴ms، layout ~۷ms، raster ~۶ms)؛ بقیه‌ی زمان شبکه است.

## اسپرینت ۵ (بعدی) — Grid، پارس استریمی و پنجره
- [ ] **CSS Grid** (template rows/columns، `fr`، `repeat()`، `gap`، `grid-column`/`grid-row` با span، auto-placement)
- [ ] **پارس استریمی**: توکنایز chunk به chunk حین دانلود و شروع preload پیش از پایان HTML
- [ ] `position: sticky` واقعی و stacking context برای `opacity`/`transform`
- [ ] متن در SVG، GIF (فریم اول)، `background-image`
- [ ] **پنجره‌ی واقعی** در `oriuom-shell` (winit) با اسکرول؛ سپس raster روی GPU (wgpu) و compositor روی نخ جدا
- [ ] فونت‌های وب (`@font-face` با WOFF2)، استایل موازی با style sharing cache (هدف: style لاتین زیر ۲۰ms)
- [ ] HTTP/2، کش دیسک؛ criterion برای بنچمارک‌ها
