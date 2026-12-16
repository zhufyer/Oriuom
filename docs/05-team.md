# ساختار تیم (مدل Big-Tech)

| تیم | مالکیت | نقش‌ها |
|---|---|---|
| Core Platform | base، engine، CI، بنچمارک | Tech Lead، ۲ مهندس سیستم |
| Parsing & DOM | html، dom | ۲ مهندس (تجربه‌ی WHATWG spec) |
| Style & Layout | css، style، layout | ۳ مهندس (تجربه‌ی Gecko/Blink layout) |
| Graphics | paint، compositor | ۲ مهندس گرافیک (Vulkan/Metal/DX12) + ۱ متخصص سخت‌افزار GPU |
| Networking | net | ۲ مهندس (QUIC، TLS) |
| JS & Bindings | js، WebIDL | ۲ مهندس |
| Security | sandbox، site isolation، fuzzing | ۲ مهندس امنیت |
| Performance | پروفایلینگ، بودجه‌ها | ۱ مهندس perf + ۱ مهندس سخت‌افزار (cache، NUMA، power) |
| Product/UI | shell و رابط | ۱ PM، ۱ طراح، ۲ مهندس |

## فرایند
- اسپرینت دوهفته‌ای، RFC برای هر تغییر معماری در `docs/rfcs/`
- Code review دونفره برای `unsafe`
- هفتگی: جلسه‌ی perf با داشبورد رگرسیون
