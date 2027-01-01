---
name: tao-app
description: Tạo, sửa hoặc xóa app trên màn hình chính của điện thoại này (statusd). Dùng khi người dùng muốn có một app, công cụ, trò chơi, tiện ích hay màn hình mới mở được từ launcher, muốn đưa một lệnh lên màn hình chính, hoặc muốn sửa một app đã có trong /opt/work/apps.
---

# Tạo app cho màn hình chính

Đọc `/opt/work/apps/.sdk/HUONG-DAN.md` trước khi viết. Người dùng đang cầm điện thoại này, không có máy tính: làm hết ở đây.

1. Lệnh hay chương trình chữ có sẵn thì chỉ cần một `app.json` với `"kind": "terminal"`. Còn lại: `sh /opt/work/apps/.sdk/tao.sh THU-MUC "Tên"`.
2. Sửa `src/main.rs` và `app.json`, rồi `sh /opt/work/apps/.sdk/build.sh THU-MUC`.
3. Chạy `/usr/local/sbin/statusd --try /opt/work/apps/THU-MUC` với các bước chạm, gõ mà người dùng sẽ làm, và `--shot`. Mở ảnh ra xem: chữ có bị cắt hay
   chồng nhau không, nút có chạy đúng không. Sửa đến khi đúng.
4. Nói ngắn gọn app làm gì và tìm nó ở đâu trên màn hình chính. Không cần khởi động lại gì.

- Đừng sửa statusd hay khởi động lại nó: phiên Claude này chạy bên trong nó và sẽ bị tắt theo.
- Chỉ đặt `"root": true` khi người dùng đồng ý, và nói rõ app cần nó để làm gì.
- Sửa app đã có: giữ nguyên các file dữ liệu trong thư mục của nó. `--try` cũng ghi vào dữ liệu đó.
