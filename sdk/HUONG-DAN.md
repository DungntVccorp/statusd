# Viết app cho màn hình chính của statusd

Mỗi app là **một thư mục trong `/opt/work/apps/`** có file `app.json`. Màn hình chính tự thấy app mới, app sửa và app bị
xóa trong vòng 5 giây. Không phải sửa, build lại hay khởi động lại statusd.

Mỗi app là một chương trình riêng: nó chạy khi được mở và **bị tắt khi người dùng rời trang hoặc màn hình tắt**. App hỏng
không kéo theo màn hình chính.

## Làm một app mới

```sh
cd /opt/work/apps
sh .sdk/tao.sh may-tinh "Máy tính"     # tạo /opt/work/apps/may-tinh từ mẫu
# sửa may-tinh/src/main.rs và may-tinh/app.json
sh .sdk/build.sh may-tinh              # build, đặt chương trình vào may-tinh/app
/usr/local/sbin/statusd --try may-tinh --shot /tmp/a.png     # chạy thử không cần màn hình, chụp lại trang
```

Lần build đầu tiên tải và build thư viện vẽ chữ (khoảng 40 giây, cần mạng). Các lần sau vài giây. Máy nóng tới khoảng
70 °C khi build, nên chỉ build một app một lúc. Build lúc Claude Code đang mở vẫn đủ RAM.

Xem ảnh vừa chụp trước khi báo là xong. Xóa app: xóa thư mục của nó.

## app.json

```json
{ "name": "Máy tính", "run": "./app", "sign": "+−", "color": "#2F7D5B" }
```

| Mục | Ý nghĩa |
|---|---|
| `run` | bắt buộc: lệnh để chạy, trong thư mục của app. Cần biến môi trường thì viết `env TEN=1 ./app` |
| `name` | tên dưới biểu tượng; không có thì là tên thư mục. Khoảng 12 ký tự là vừa |
| `kind` | `"screen"`: app tự vẽ (mặc định). `"terminal"`: chương trình chữ như `htop`, chạy trên trang terminal |
| `sign` | 1 đến 3 ký tự trên biểu tượng; không có thì là chữ đầu của tên. Không dùng được emoji |
| `color` | màu biểu tượng, `#RRGGBB` |
| `pin` | `true`: hỏi mã PIN khi mở. Mặc định `true` với terminal, `false` với screen |
| `root` | `true`: app được dùng `doas`, và luôn hỏi PIN. Chỉ bật khi thật sự cần |

Mục lạ hay sai kiểu thì biểu tượng có dấu `!`; chạm vào để đọc lỗi. Tên thư mục chỉ có chữ không dấu, số, `-`, `_`, `.`.
Màn hình chính có chỗ cho 21 app, xếp theo tên thư mục. Thư mục bắt đầu bằng dấu chấm bị bỏ qua.

App terminal thường không cần code. Ví dụ `/opt/work/apps/htop/app.json`:

```json
{ "name": "htop", "run": "htop", "kind": "terminal" }
```

## App tự vẽ, bằng Rust

Mẫu trong `.sdk/mau/src/main.rs` có đủ: nút bấm, gõ chữ tiếng Việt, lưu dữ liệu. Thư viện là `.sdk/rust/src/lib.rs`, một
file, đọc được hết.

```rust
use app::{App, Event, BG, WHITE};
fn main() {
    let mut a = App::new();
    loop {
        a.clear(BG);
        a.centered(360.0, 300.0, 60.0, "Xin chào", WHITE);
        a.show();                                  // đưa lên màn hình
        let Some(e) = a.next() else { break };     // chờ; None: trang đã đóng
        if let Event::Up(x, y) = e { /* … */ }
    }
}
```

- **Khung vẽ** rộng 720, cao `a.height`: 1188 khi không có bàn phím, 706 khi có. Gốc ở góc trên bên trái. Phần đầu trang có nút `‹`
  và tên app là của statusd, app không vẽ.
- **Vẽ:** `clear rect round circle line shape dot text centered width wrap button`. Toạ độ là `f32`, màu là `(đỏ, lục, lam)`.
  `y` của chữ là đường chân chữ. Màu có sẵn: `BG PANEL PRESSED WHITE GREY BLUE GREEN YELLOW RED`.
- **Sự kiện:** `Down Move Up` (ngón tay), `Type Erase Enter` (bàn phím), `Size` (bàn phím vừa mở hay đóng), `Time`.
- **Bàn phím:** `a.keyboard(true)`; dùng `edit(&mut chữ, &e)` để áp dụng thay đổi. Gõ Telex và gợi ý từ do statusd lo.
- **Đồng hồ, tự cập nhật:** `a.wait(Duration::from_secs(1))` trả về `Event::Time` khi hết giờ.
- **Mạng và việc lâu:** làm trong luồng riêng, rồi dùng `wait` để xem kết quả. Đang chờ mạng mà không gọi `next`/`wait` thì app đứng hình.

Kích thước dễ chạm: nút cao ít nhất 88, chữ thường 30–40, tiêu đề 48–60.

## Nhẹ

Máy có 1 GB RAM và còn phải chạy Claude Code.

- App mẫu dùng 0,1 MB của riêng nó, 5 MB tính cả khung hình và font. `--try` in hai số này ra; của riêng quá 20 MB thì xem lại.
- Chỉ vẽ khi có gì đổi. Không vẽ liên tục, không `wait` ngắn hơn cần thiết.
- Thêm ít thư viện thôi: mỗi thư viện là thời gian build, RAM lúc build và dung lượng.
  Gọi web: `wget -qO- URL` qua `std::process::Command` thường là đủ.

## Lưu dữ liệu

App chạy trong thư mục của nó. **Lưu ngay khi có thay đổi**, không đợi lúc thoát: app có thể bị tắt bất cứ lúc nào. Ghi ra file mới rồi
đổi tên đè lên, như trong mẫu.

## Thử

```sh
/usr/local/sbin/statusd --try may-tinh --tap 360,372 --tap 360,600 --type "chào" --wait 500 --shot /tmp/a.png
```

Với app mẫu: chạm nút đếm, chạm ô ghi chú để mở bàn phím, rồi gõ. `--type` báo lỗi khi app chưa mở bàn phím.

Các bước chạy theo thứ tự: `--tap X,Y`, `--drag X,Y,X,Y`, `--type CHỮ` (`\n` là Enter), `--wait MS`, `--shot FILE.png`. Ảnh là cả trang
720x1280. **Toạ độ của `--tap` là toạ độ trong ảnh này**; app nhận `y` nhỏ hơn 92, vì phần đầu trang cao 92.

Lệnh này chạy app thật, với dữ liệu thật trong thư mục của nó.

App ghi lỗi ra stderr, statusd giữ trong `app.log` ở thư mục của app (mới lại mỗi lần mở).

| Thấy | Nguyên nhân hay gặp |
|---|---|
| `not found` | chưa build, hoặc `run` sai đường dẫn |
| "Đang mở…" mãi | app chưa gọi `show()`, hoặc đang chờ mạng trước đó |
| app dừng, `exit status: 101` | Rust panic; đọc `app.log` |
| `doas` không chạy | cần `"root": true` |
| chữ hiện thành ô vuông | ký tự không có trong font Inter, như emoji |

## Ngôn ngữ khác

App `screen` chỉ cần nói theo từng dòng chữ, nên viết bằng gì cũng được.

- Ảnh: file số `$APP_FD`, đã mở sẵn. 720x1188 điểm, mỗi điểm 4 byte `B G R 0`, từng hàng liền nhau. Dùng `mmap` (chung, đọc và ghi)
  hoặc ghi vào `/proc/self/fd/$APP_FD`. Không đổi được kích thước: trong shell phải mở bằng `1<>`, không phải `>`.
- statusd gửi vào stdin: `size RỘNG CAO`, `down X Y`, `move X Y`, `up X Y`, `type CHỮ` (không cắt dấu cách), `erase SỐ`, `enter`,
  `shown`. Dòng lạ thì bỏ qua. stdin đóng nghĩa là phải thoát.
- App ghi ra stdout, mỗi dòng ghi ngay (flush): `frame` khi ảnh đã vẽ xong, `keyboard on`, `keyboard off`. Chờ `shown` rồi mới vẽ ảnh tiếp.

## Quyền

App chạy bằng user sở hữu `/opt/work`, không phải root. Không có `"root": true` thì `doas` và `su` không hoạt động trong app. Điều
đó chỉ ngăn lỗi vô ý: app vẫn đọc và sửa được mọi file của user này. Chỉ thêm app mà bạn tin.
