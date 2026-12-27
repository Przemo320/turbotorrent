#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>
#include <shellapi.h>
#include <shobjidl.h>

#include <memory>

#include "win32_window.h"

// Native Win32 host window for TurboTorrent: handles drag-and-drop (.torrent),
// System Tray icon & notifications, ITaskbarList3 progress, Single-Instance IPC,
// and user-level .torrent / magnet: registry associations.
class FlutterWindow : public Win32Window {
 public:
  explicit FlutterWindow(const flutter::DartProject& project);
  virtual ~FlutterWindow();

 protected:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  void InitTrayIcon(HWND hwnd);
  void RemoveTrayIcon();
  void ShowTrayMenu(HWND hwnd);
  void RestoreFromTray(HWND hwnd);

  flutter::DartProject project_;
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>
      window_channel_;
  ITaskbarList3* taskbar_list_ = nullptr;
  NOTIFYICONDATAW tray_nid_{};
  bool tray_added_ = false;
  bool prevent_close_ = false;
  bool minimize_to_tray_ = false;
  bool is_english_ = false;
  bool has_dwm_caption_color_ = false;
  bool last_maximized_ = false;
  int min_width_ = 960;
  int min_height_ = 640;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
