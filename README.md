<div align="center">

<img src="settings/ngosen-256.png" alt="Logo Ngó Sen" width="128">

# Ngó Sen cho Windows

**Bộ gõ tiếng Việt hiện đại, gọn nhẹ và thông minh cho Windows 10 & 11.**

[![Release](https://img.shields.io/github/v/release/ngosen/wingosen?label=version&color=1f6e5c)](https://github.com/ngosen/wingosen/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0-1f6e5c)](LICENSE)
[![Windows](https://img.shields.io/badge/Windows-10%20%C2%B7%2011%20(64--bit)-c9a96e)](#cai-dat)
[![Stars](https://img.shields.io/github/stars/ngosen/wingosen?style=flat&label=stars&color=c9a96e)](#luot-sao)

[Tính năng](#tinh-nang) · [Cài đặt](#cai-dat) · [Cửa sổ cài đặt](#cua-so-cai-dat) · [Ứng dụng đã thử](#ung-dung-da-thu) · [Gỡ cài đặt](#go-cai-dat) · [English](#english)

</div>

---

**Ngó Sen cho Windows** là bộ gõ tiếng Việt miễn phí, mã nguồn mở, dùng chung lõi gõ với [Ngó Sen trên Linux](https://github.com/ngosen/ngosen). Bộ gõ hỗ trợ **Telex và VNI**, chạy trên Windows 10 (1903 trở lên) và Windows 11 mà không cần cài thêm thư viện nào.

### Điểm khác biệt

Khác với UniKey hay EVKey vốn "móc" bàn phím, Ngó Sen gõ qua **Text Services Framework (TSF)**, hệ thống bộ gõ chính thức của Windows, giống cách các bộ gõ có sẵn của Windows hoạt động. Nhờ vậy:

- **Gõ tự nhiên hơn:** ở nơi app cho phép (như Notepad), chữ hiện và sửa thẳng tại chỗ, không gạch chân.
- **Hợp với từng app:** bộ gõ tự chọn cách sửa chữ cho Notepad, Word, trình duyệt, Zalo, WPS Office (cả bản 32-bit), VS Code hay Windows Terminal.
- **Đổi Anh/Việt như mọi bộ gõ của Windows:** với **Theo Windows**, `Win+Space` dùng được để đổi giữa bàn phím tiếng Anh và Ngó Sen trong mọi app.
- **Nhẹ:** bộ gõ và cửa sổ cài đặt đều viết bằng Rust, gọi thẳng các hàm có sẵn của Windows.

### Những tiện ích đáng chú ý

- **Giữ đúng từ tiếng Anh và sửa chữ gõ sai:** từ tiếng Anh lỡ bị đổi dấu được trả lại (`issue`), phím thừa được bỏ (`dduowjcd` → `được`), từ dính được tách (`coongty` → `công ty`) và chữ gõ trượt phím được sửa (`phmi` → `phim`).
- **Đoán dấu (tuỳ chọn):** thêm dấu cho chữ gõ không dấu (`toi di hoc` → `toi đi học`), học dần từ chính chữ bạn gõ, lưu ngay trên máy.
- **Tiện cho việc hằng ngày:** gõ tắt, tự bung chữ viết tắt khi chat (`ko` → `không`, `dc` → `được`) và chuyển mã (`TCVN3`, `VNI Windows`… → `Unicode`).
- **Dễ cấu hình:** thay đổi được lưu và áp dụng ngay, có ô gõ thử và trang **Kiểm tra máy** để phát hiện xung đột với bộ gõ khác.

## Mục lục

- [✨ Tính năng nổi bật](#tinh-nang)
- [📦 Cài đặt](#cai-dat)
- [⚙️ Cửa sổ cài đặt](#cua-so-cai-dat)
- [🖥️ Ứng dụng đã thử](#ung-dung-da-thu)
- [🗑️ Gỡ cài đặt](#go-cai-dat)
- [🛠️ Dành cho nhà phát triển](#nha-phat-trien)
  - [Cách build](#cach-build)
  - [Cấu trúc repository](#cau-truc-repository)
- [📜 Giấy phép](#giay-phep)
- [English](#english)
- [⭐ Lượt sao](#luot-sao)

<a id="tinh-nang"></a>

## ✨ Tính năng nổi bật

- **Kiểu gõ:** Telex, VNI hoặc Telex + VNI. Mặc định đặt dấu thanh theo kiểu mới (`hoà`, `thuý`); có thể đổi sang kiểu cũ trong cài đặt.
- **Hai cách chuyển Anh/Việt** nằm trong trang **Gõ chữ** của cửa sổ cài đặt. **Theo Windows** (mặc định) chuyển giữa hai bàn phím `VIE` và `ENG` của Windows. Với **Chỉ Ngó Sen**, Ngó Sen tự chuyển giữa tiếng Việt (`V`) và tiếng Anh (`E`) và cất hai bàn phím đó của Windows. Bạn cũng chọn được phím chuyển ở trang này.
- **Cứu chữ:** quên bật tiếng Việt, đã gõ `tieengs vieetj`, chỉ cần chuyển sang `V` là thành `tiếng việt`. Bấm `Esc` trong 5 giây để lấy lại chữ đã gõ. Có ở **Chỉ Ngó Sen**. Với **Theo Windows**, Ngó Sen không nhận phím khi gõ tiếng Anh.
  - Chỉ sửa khi mọi chữ vừa gõ đều thành chữ có dấu và không chữ nào là từ tiếng Anh thông dụng (`check this` giữ nguyên). Bấm chuột, `Enter` hay phím mũi tên thì tính lại từ đầu.
  - Không chạy trong ô mật khẩu, ô số, ô địa chỉ, cửa sổ dòng lệnh, trình soạn code, Notepad++, Excel, LibreOffice, Telegram, Zalo, app Java và Notepad của Windows 10.
- **Phím chốt chữ:** nhấp riêng phím `Ctrl` (có thể đổi sang `Shift` hoặc tắt) để giữ nguyên từ đang gõ như đang thấy, để các phím gõ tiếp không ghép dấu vào từ đó. Ở nơi sửa chữ tại chỗ (Notepad, app WPF), nhấp liên tiếp trên một từ chỉ gõ bằng chữ cái sẽ đổi qua lại giữa dạng phím đã gõ và dạng có dấu (`tiếng` ↔ `tieengs`); từ đang hiện dạng phím (`tunx`) được lên dấu ngay ở lần nhấp đầu.
- **Đổi dấu thanh giữa từ:** đặt con trỏ vào giữa từ rồi bấm phím Telex `s`, `f`, `r`, `x`, `j` hoặc `z` (bỏ dấu) để đổi ngay dấu thanh của cả từ, giữ nguyên vị trí con trỏ mà không cần bôi đen. Bấm lại cùng phím để trả từ về như cũ và chèn chữ cái đó. Dùng được trong Notepad của Windows 11, Firefox, Word, PowerPoint và trên các trang web mở bằng trình duyệt nhân Chromium (Chrome, Edge…). Trình soạn mã, terminal, ô mật khẩu, Notepad++ và các ứng dụng chat dùng Electron vẫn chèn chữ như thường.
- **Xử lý khi kết thúc từ:**
  - `Space` và các dấu câu không tạo dấu sẽ trả lại từ tiếng Anh bị nhảy dấu (`issue`, không thành `isue`). Trong terminal, `Enter` cũng làm vậy (`less`, không thành `les`), không bung gõ tắt hay chữ viết tắt.
  - Ở nơi `Backspace` lấy lại được chữ (không phải terminal hay Excel chẳng hạn), `Space` còn bỏ phím thừa (`dduowjcd` → `được `) và tách từ dính (`coongty` → `công ty `). Bấm `Backspace` ngay sau phím `Space` đó để trả lại từ như trước khi bấm (`đượcd`, `côngty`). Không thích thì tắt **Tự bỏ phím thừa và thêm dấu cách** ở trang **Nâng cao**.
- **Đoán chữ:**
  - *Sửa lỗi trượt phím* (mặc định tắt): sửa chữ gõ trượt phím (`xem phmi` → `xem phim`); với Telex sửa được cả chữ trượt hai, ba phím (`rhyws` → `thứ`).
  - *Sửa lỗi hỏi, ngã* (bật sẵn): dấu hỏi, dấu ngã gõ nhầm được sửa khi bấm dấu cách (`chổ` → `chỗ`, `cũa` → `của`). Bấm Backspace ngay sau đó để lấy lại chữ đã gõ.
  - *Đoán dấu* (tắt sẵn): thêm dấu cho chữ gõ không dấu (`toi di hoc` → `toi đi học`). Vì nó đổi cả chữ bạn cố ý gõ không dấu (như `mac`), tính năng này để tắt sẵn.
  - Bấm `Backspace` ngay sau dấu cách để trả lại chữ như đã gõ. Ngó Sen học từ chữ có dấu bạn gõ để đoán đúng hơn; dữ liệu lưu ở `%LOCALAPPDATA%\NgoSen\learned-diacritics`, chỉ trên máy này, không gửi đi đâu.
  - Chưa chạy trong Excel, LibreOffice, Telegram, app Java và vài app khác.
  - Bật hoặc tắt riêng cho một app ở trang **Theo từng app**. Terminal (Windows Terminal, PowerShell, cmd) luôn tắt cho tới khi bạn bật riêng. Ở đó `Space` chỉ sửa chữ gõ lộn hai phím hoặc thừa một phím, và chỉ khi rất chắc (`khasch hnagf` → `khách hàng`), nên nhiều chữ vẫn để nguyên; tên lệnh quen thuộc và tên tệp như `foo.ko` không bị đổi, nhưng tên tệp có dấu cách thì có thể bị. Với VNI chỉ sửa chữ có hai chữ cái gõ lộn (`kha1ch hnag2` → `khách hàng`), kiểu Telex + VNI chưa sửa được chữ có số; `Backspace` ngay sau đó trả lại chữ đã gõ. Windows không báo cho bộ gõ biết lúc terminal hỏi mật khẩu, nên mật khẩu có dấu cách cũng có thể bị sửa.
  - Terminal bên trong VS Code và các trình soạn làm từ nó cũng vậy: chỉ sửa khi bạn bật riêng cho trình soạn đó.
- **Gõ tắt (macro):** gõ chữ tắt kèm `Space` hoặc dấu câu để bung thành cả cụm, mặc định theo kiểu viết hoa/thường của chữ tắt. `Enter` cũng bung gõ tắt trong Notepad, Notepad++, trình duyệt và app Electron, nhưng không bung trong terminal. *Gõ tắt không chạy trong ô tìm kiếm của Start và các app chạy cách ly (app-container), vì chúng không đọc được bảng gõ tắt.*
  - Mỗi chữ tắt chọn được lúc dùng: **Cả hai**, **Gõ tiếng Việt** hoặc **Gõ tiếng Anh**. Khi biểu tượng là `E`, chữ tắt **Gõ tiếng Anh** luôn bung, còn **Cả hai** chỉ bung khi bật **Dùng cả khi gõ tiếng Anh** (bật sẵn khi cài mới, tắt sẵn khi nâng cấp).
  - Muốn bung chữ tắt ở `E`, chọn **Chỉ Ngó Sen** trong **Cách chuyển Anh/Việt**. Với **Theo Windows**, Ngó Sen không nhận phím khi gõ tiếng Anh. Ở `E`, chữ tắt không bung trong ô mật khẩu, ô riêng tư (như cửa sổ ẩn danh), cửa sổ dòng lệnh, trình soạn code, Excel và app đặt **Luôn tắt**.
- **Chữ viết tắt khi chat (mặc định tắt):** các chữ quen thuộc như `ko` → `không`, `dc` → `được` tự bung khi bấm `Space`, `Enter` hoặc dấu kết câu, chỉ ở nơi `Backspace` lấy lại được chữ (không phải terminal hay Excel chẳng hạn). Trong Zalo, `Enter` không bung.
  - Giữ nguyên trong các chuỗi như `ae@x`, `ko_x`, hoặc khi bấm `Shift+Space`.
  - Bấm `Backspace` ngay sau phím `Space` vừa bung để trả lại chữ viết tắt; sau `Enter` hay dấu câu thì chỉ xoá phím đó.
  - Chữ nào muốn luôn giữ nguyên thì chọn trong danh sách ở cửa sổ cài đặt (lưu tại `%LOCALAPPDATA%\NgoSen\kept-chat-shorthand`). Nếu trùng với một gõ tắt, gõ tắt được ưu tiên.
- **Trình soạn code xây từ VS Code** *(VS Code, Cursor, Windsurf, Antigravity…)*: terminal tích hợp được xử lý như console. Một ô nhập ở đó được tính là terminal cho tới khi nó hiện ra một phím đã nhận (chữ số, dấu câu, `Backspace` xoá được chữ, hoặc chữ sau con trỏ), nên câu lệnh không bao giờ bị bung chữ viết tắt, đoán chữ, bỏ phím thừa hay bung gõ tắt ở phím `Enter`. Chữ gõ trượt phím ở đó chỉ được sửa khi bạn bật riêng cho trình soạn. Các ô nhập của chính trình soạn có thể chưa áp dụng những tính năng này cho vài từ đầu.

<a id="cai-dat"></a>

## 📦 Cài đặt

1. Tải `NgoSen-Setup-<version>.exe` ở trang [Releases](https://github.com/ngosen/wingosen/releases).
2. Chạy từ chính tài khoản Windows sẽ dùng để gõ. Trình cài đặt hỏi quyền quản trị viên ngay khi mở.
   - *Cài không xong hoặc đứng lâu:* trình cài đặt ghi từng bước vào một tệp nhật ký và chỉ chỗ của tệp khi báo lỗi, thường là `C:\Program Files\NgoSen Setup\setup.log` (cài xong thì tệp nằm ở `C:\Program Files\NgoSen\setup.log`). Hãy gửi kèm tệp này khi báo lỗi; nó không chứa chữ đã gõ.
   - *Cài không hiện cửa sổ:* dùng `/S`. Mã thoát: `0` xong, `3010` cần đăng xuất hoặc khởi động lại, `2` từ chối trước khi thay đổi gì, `1` lỗi, `1618` một lần cài hoặc gỡ khác còn đang chạy.
   - Trình cài đặt chạy cùng bộ script với `install.cmd` trong thư mục `dist/ngosen-…`; tệp `install.cmd` đó cũng chạy độc lập được.

**Việc cài đặt gồm hai phần:**

- **Phần cho máy (cần quyền quản trị viên):** cài vào `C:\Program Files\NgoSen` (DLL x86 vào `C:\Program Files (x86)\NgoSen`) và đăng ký DLL dưới tên `ngosen-tsf-*.dll` (x64) và `ngosen-tsf32-*.dll` (x86). Mỗi bản build có tên DLL mới, vì DLL đang nạp trong một app đang chạy thì không ghi đè được.
- **Phần cho người dùng:** thêm Ngó Sen vào danh sách bộ gõ tiếng Việt của tài khoản, áp dụng cài đặt, tạo mục trong Start menu và bật chương trình nền nhỏ giữ biểu tượng `V` / `E`. Người dùng thường nhập mật khẩu của tài khoản khác ở hộp thoại hỏi quyền vẫn nhận Ngó Sen trong chính tài khoản của mình. Tài khoản thứ hai trên cùng máy chạy lại trình cài đặt để nhận Ngó Sen; với `install.cmd` thì không cần hỏi quyền nữa khi bản build này đã có sẵn.

> **Lưu ý sau khi cài:**
> - **Đổi Anh/Việt:** cài mới giữ phím của Windows (`Win+Space` và phím đổi ngôn ngữ mặc định `Alt+Shift`). Cập nhật giữ phím đang dùng (`Ctrl+Shift` ở bản 1.5).
> - **Tránh xung đột:** các bàn phím tiếng Việt khác đã có (Telex, Number Key, bố cục tiếng Việt của Windows hay bộ gõ khác) được bỏ khỏi danh sách để `Win+Space` không nhảy nhầm; nếu một trong số đó từng là mặc định, Ngó Sen trở thành mặc định. Chương trình tự móc bàn phím như UniKey hay EVKey thì không tắt theo cách này được: Ngó Sen cảnh báo khi có một chương trình như vậy đang chạy.
> - **Windows 10:** `Win+Space` có thể dừng ở mục "Vietnamese – US keyboard" không có Ngó Sen; chương trình nền tự đưa về Ngó Sen ngay sau đó.
> - **Hàng phím số gõ ra chữ ă â ê ô:** Windows còn giữ bàn phím tiếng Việt cũ của nó. Khởi động lại (hoặc đăng xuất rồi đăng nhập lại) một lần là hết; bộ cài và trang Kiểm tra máy sẽ báo khi cần.
> - **Cài lại ngay sau khi gỡ:** lần cài tiếp theo sẽ chờ khởi động lại máy để xoá các tệp mà DLL cũ còn giữ mở.

<a id="cua-so-cai-dat"></a>

## ⚙️ Cửa sổ cài đặt

Mở **"Ngó Sen"** từ Start menu, hoặc nhấp chuột phải vào biểu tượng cạnh đồng hồ và chọn **"Cài đặt…"**. Thay đổi được lưu và áp dụng ngay cho các app đang chạy.

- **Gõ chữ:** bật/tắt gõ tiếng Việt, kiểu gõ, phím chuyển Anh/Việt (phím của Windows, **Alt+Z** hoặc tổ hợp tự chọn), khởi động cùng Windows, ô gõ thử, Sửa lỗi trượt phím và việc học; trang **Chữ đã học** để xem, quên từng chữ hoặc **Quên hết**.
  - **Cách chuyển Anh/Việt** nằm ngay dưới **Phím chuyển Anh/Việt**. Trước đây, mục này có tên **Báo Anh / Việt trên thanh tác vụ** ở trang **Nâng cao**.
    - **Theo Windows** (mặc định) chuyển giữa hai bàn phím `VIE` và `ENG`. `Ctrl+Shift` hoặc `Alt+Shift` đã chọn là phím của Windows, vẫn dùng được khi chương trình giữ biểu tượng cạnh đồng hồ không chạy.
    - Với **Chỉ Ngó Sen**, bạn đổi giữa tiếng Việt (`V`) và tiếng Anh (`E`) bằng `Ctrl+Shift`, `Alt+Shift`, phím tự chọn hoặc bấm chữ `V` / `E` cạnh đồng hồ. Ngó Sen cất bàn phím tiếng Anh và tiếng Việt của Windows, nên cạnh đồng hồ chỉ còn một chữ `V` / `E`. Bàn phím của các ngôn ngữ khác vẫn còn, kể cả một tiếng Anh thứ hai như English (United Kingdom), vì Windows luôn giữ ít nhất một bàn phím cho mỗi ngôn ngữ. Khi chương trình giữ biểu tượng không chạy, `Ctrl+Shift` vẫn đổi được `V` / `E` trong hầu hết app. Chọn **Theo Windows** thì bàn phím tiếng Anh trở lại. Gỡ Ngó Sen thì mọi bàn phím đã cất trở lại. Nếu Windows đang hiện bằng tiếng Việt thì tiếng Việt vẫn nằm trong danh sách.
    - Nếu đang dùng **Kiểu UniKey** từ version trước, Ngó Sen tự chuyển sang **Chỉ Ngó Sen** một lần khi cập nhật và hiện một thông báo. Việc này chỉ áp dụng khi máy có đúng một tiếng Anh với bàn phím US và phần tiếng Việt, nếu có, chỉ dùng bàn phím có sẵn của Windows. Máy có bàn phím khác (như UK, Dvorak), thêm ngôn ngữ hoặc có bộ gõ tiếng Việt của hãng khác thì giữ cách cũ. Ô chọn vẫn hiện **Kiểu UniKey** cho tới khi bạn chọn cách khác, và cạnh đồng hồ vẫn có thêm `ENG`.
- **Gõ nhanh:** bật/tắt gõ tắt, bảng gõ tắt có tìm kiếm, nhập và xuất tệp, chọn lúc dùng cho từng chữ tắt; chữ viết tắt khi chat kèm danh sách chữ giữ nguyên; chỗ `w` gõ `ư` và `[ ]` gõ `ơ ư`; gõ ngắn cho Telex và VNI: một phím cho âm cuối (`khoog` → `không`) và cho phụ âm đầu (`zi` → `đi`); hai lần `Space` thành `. `, tự viết hoa đầu câu, tự viết hoa đầu dòng. Gõ ngắn và ba mục cuối tắt sẵn, giống trên Linux.
- **Nâng cao:** sửa lỗi hỏi/ngã, Đoán dấu, số lần trả lại trước khi giữ nguyên một chữ như đã gõ, giữ nguyên từ không phải tiếng Việt, phím chốt chữ, bảng mã, cách bỏ dấu, Chữ của tôi, `--` thành `—`, biểu tượng có màu, chữ `V` / `E` đơn giản cạnh đồng hồ, hoặc không hiện (**Chỉ Ngó Sen** thì vẫn hiện).
- **Chuyển mã:** đổi đoạn chữ dán vào giữa các bảng mã tiếng Việt (`TCVN3`, `VNI Windows`, `VISCII`… sang `Unicode` hoặc ngược lại), đổi chữ hoa/thường, bỏ dấu rồi sao chép kết quả. Phím tắt `Ctrl+Shift+F9` hoặc `Ctrl+Alt+F9` (tắt sẵn) đổi thẳng đoạn chữ đang chọn trong app: trong Word đổi từng chữ cái một để giữ định dạng của từng chữ; ở nơi khác đổi qua clipboard rồi trả lại clipboard. App nào không cho đổi thẳng thì chép đoạn chữ, chọn **Chuyển mã clipboard** trong menu của biểu tượng `V` / `E` rồi dán (chỉ giữ chữ, không giữ định dạng). Mục này tự nhận ra đoạn chữ là `TCVN3`, `VNI Windows` hay `Unicode`; đoạn quá ngắn thì dùng bảng mã gốc đã chọn.
- **Sao lưu:** lưu mọi cài đặt, bảng gõ tắt, Chữ của tôi và chữ viết tắt để nguyên ra một tệp, có thể kèm chữ đã học, rồi khôi phục trên máy này hoặc máy khác. Khôi phục thay cho những gì đang dùng và hoàn tác được. Nhận cả tệp sao lưu của Ngó Sen trên Linux.
- **Kiểm tra máy:** kiểm tra những gì trình cài đặt đã thiết lập, cảnh báo khi còn bàn phím tiếng Việt khác hoặc có bộ gõ khác chạy nền ghi đè phím (UniKey, EVKey, OpenKey, GoTiengViet), bật/tắt ghi nhật ký (`Log`) và sao chép báo cáo.
- **Giới thiệu:** phiên bản, trang web, nơi báo lỗi và ghi công. Công tắc **Báo khi có bản mới** bật sẵn để chương trình nền nhỏ giữ biểu tượng `V` / `E` hỏi GitHub tối đa một lần mỗi ngày (GitHub chỉ thấy địa chỉ IP như khi mở trang bằng trình duyệt và không nhận chữ đã gõ). Khi có bản mới, biểu tượng báo một lần cho mỗi bản (nhấp vào thông báo để mở trang tải bản đó), menu chuột phải có **"Đã có bản \<version>, tải về…"** ở đầu và trang này hiện **"Đã có Ngó Sen \<version>"** cùng nút **Tải về** để bạn tự tải và cài.

<details>
<summary><b>Cấu hình và nhật ký (dành cho người rành kỹ thuật)</b></summary>

Cài đặt lưu ở `HKCU\Software\NgoSen` (`settings/keys.tsv` liệt kê các giá trị cửa sổ cài đặt chỉnh); bảng gõ tắt nằm ở subkey `Macros`.

- `Log` (DWORD): `0` tắt (mặc định), `1` ghi sự kiện vào `%LOCALAPPDATA%\NgoSen\ime.log`, `2` thêm một dòng cho mỗi quyết định xử lý phím. *Nhật ký chỉ lưu sự kiện và bộ đếm, không bao giờ lưu chữ đã gõ hay dòng gõ tắt.*
- `Mode` (chuỗi, không có trong cửa sổ cài đặt): `auto` (mặc định), `inplace` hoặc `composition` chọn cách TSF sửa một từ. Terminal và các app được sửa qua cửa sổ của chúng vẫn đi đường riêng.
- `UpdateCheck` (DWORD) trong `HKCU\Software\NgoSen` dùng `1` để bật (mặc định) và `0` để tắt. Nếu quản trị viên đặt `UpdateCheck` thành `0` trong `HKLM\SOFTWARE\NgoSen` thì tính năng tắt cho mọi người dùng và công tắc bị mờ.

</details>

<a id="ung-dung-da-thu"></a>

## 🖥️ Ứng dụng đã thử

Ngó Sen tự chọn cách sửa chữ cho từng nhóm app:

| Nhóm ứng dụng | Cách xử lý chữ |
| :--- | :--- |
| **App hỗ trợ đầy đủ TSF** *(Notepad)* | Sửa trực tiếp tại chỗ rồi đọc lại. |
| **Word và PowerPoint** | Dùng composition ngay từ chữ cái đầu, để hoàn tác một từ chỉ trong một bước. |
| **Cửa sổ Chromium** *(trình duyệt, app Electron, WebView2)* | Dùng composition. |
| **App IMM32 có báo lại văn bản** | Sửa qua cửa sổ của app: lệnh trình soạn thảo trong Notepad++ và các trình soạn Scintilla khác, `Backspace` và ký tự ở nơi khác. |
| **App IMM32 không báo văn bản** *(app Java, LibreOffice, WPS Office)* | Dùng composition. |
| **Console** *(Windows Terminal, conhost, Alacritty)* | Sửa từ bằng các ký tự `DEL`. |
| **Zalo** | Gửi `Backspace` và ký tự tới cửa sổ của app. |
| **AutoCAD, UltraViewer, Telegram, Zed** | Nhớ từ theo phím đã gõ, sửa bằng `Backspace` và ký tự gửi qua hàng đợi phím. Riêng Telegram, khi con trỏ được đưa về cuối một từ cũ, từ đó được đọc qua UI Automation. |

<a id="go-cai-dat"></a>

## 🗑️ Gỡ cài đặt

Gỡ Ngó Sen trong **`Settings > Apps`** (hoặc chạy `uninstall.cmd`). Trình gỡ trả lại mọi bàn phím đã cất và khôi phục bộ gõ mặc định trước đó. Nếu Ngó Sen hoặc cửa sổ cài đặt đã đổi phím của Windows, trình gỡ trả lại các phím cũ.

- Gỡ trong **`Settings > Apps`**: giữ lại những gì Ngó Sen đã học cho lần cài sau (muốn xoá thì bấm **Quên hết** trong cửa sổ cài đặt trước khi gỡ).
- Gỡ bằng **`uninstall.cmd`**: xoá luôn cả phần đã học.

*Muốn cài lại ngay sau khi gỡ thì khởi động lại máy trước, để Windows xoá các tệp DLL cũ còn đang mở.*

<a id="nha-phat-trien"></a>

## 🛠️ Dành cho nhà phát triển

<a id="cach-build"></a>

### Cách build

Cần Docker để biên dịch chéo các DLL, chương trình khay và cửa sổ cài đặt.

```sh
cargo test -p wingosen-typing -p ngosen-tray -p ngosen-settings   # chạy test trên Linux
tools/build/build.sh x64        # build DLL x64, x86 hoặc all, vào dist/; x64 kèm chương trình khay và cửa sổ cài đặt
tools/package.sh                # cả hai DLL, cửa sổ cài đặt và script trong dist/ngosen-<version>-<stamp>/,
                                # và tạo dist/NgoSen-Setup-<version>.exe từ thư mục đó
```

<a id="cau-truc-repository"></a>

### Cấu trúc repository

- `crates/wingosen-typing`: theo dõi từ, gõ tắt và quy tắc cài đặt độc lập nền tảng; test trên Linux.
- `crates/wingosen-tsf`: DLL TSF (chỉ cho Windows).
- `crates/ngosen-tray`: chương trình nền nhỏ giữ biểu tượng `V` / `E`, đưa Windows 10 về Ngó Sen và cảnh báo bộ gõ khác đang chạy.
- `crates/ngosen-settings`: cửa sổ cài đặt, gọi thẳng hàm Windows; phần không vẽ hình test trên Linux.
- `settings/`: bảng cài đặt `keys.tsv` dùng chung cho bộ gõ và cửa sổ, tài liệu thiết kế, biểu tượng.
- `installer/`: các script cài đặt/gỡ cài đặt.
- `tools/build/`: các container biên dịch chéo DLL và các chương trình bằng llvm-mingw.
- `tools/vmtest/`, `crates/vmtest-probe`: bộ đo kiểm cho máy ảo Windows.

<a id="giay-phep"></a>

## 📜 Giấy phép

GPL-3.0-only. Lõi gõ chữ lấy từ `ngosen-bamboo` trong [ngosen/ngosen](https://github.com/ngosen/ngosen) (LGPL-2.1-or-later), xây dựng trên [bamboo-core](https://github.com/bamboo-vi/bamboo-core) (MIT).

<a id="english"></a>

## English

Ngó Sen for Windows is a Vietnamese input method built as a Text Services Framework (TSF) text service; wingosen is
only the repository name. It shares its typing core with [Ngó Sen for Linux](https://github.com/ngosen/ngosen)
and offers Telex and VNI, typo fixes and optional diacritic guessing, macros, chat abbreviations and a charset
converter. Windows switches between English and Vietnamese by default, and Ngó Sen can also switch them itself. Download
`NgoSen-Setup-<version>.exe` from [Releases](https://github.com/ngosen/wingosen/releases) and launch it from the
Windows account that will use the input method, without manually choosing Run as administrator; Windows prompts
for administrator permission when setup starts. It needs 64-bit Windows 10 or 11. Licensed under GPL-3.0-only.
The rest of this page is in Vietnamese.

<a id="luot-sao"></a>

## ⭐ Lượt sao

<a href="https://www.star-history.com/#ngosen/wingosen&amp;Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=ngosen/wingosen&amp;type=Date&amp;theme=dark">
    <img alt="Biểu đồ lượt sao GitHub của Ngó Sen cho Windows theo thời gian" src="https://api.star-history.com/svg?repos=ngosen/wingosen&amp;type=Date" width="600">
  </picture>
</a>
