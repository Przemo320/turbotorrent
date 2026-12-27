#include "flutter_window.h"

#include <dwmapi.h>
#include <flutter/standard_method_codec.h>
#include <shlobj.h>

#include <algorithm>
#include <optional>
#include <string>
#include <vector>

#include "flutter/generated_plugin_registrant.h"
#include "resource.h"
#include "utils.h"

#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "user32.lib")

namespace {
#ifndef DWMWA_CAPTION_COLOR
#define DWMWA_CAPTION_COLOR 35
#endif

constexpr UINT kTrayCallbackMsg = WM_USER + 101;
constexpr UINT kTrayIconId = 1;
constexpr ULONG_PTR kCopyDataMagic = 0x54544F52;

constexpr UINT kMenuOpen = 1001;
constexpr UINT kMenuPauseAll = 1002;
constexpr UINT kMenuResumeAll = 1003;
constexpr UINT kMenuExit = 1004;

std::string WideToUtf8(const std::wstring& wstr) {
  if (wstr.empty()) return {};
  int size_needed = WideCharToMultiByte(CP_UTF8, 0, wstr.data(),
                                        static_cast<int>(wstr.size()), nullptr,
                                        0, nullptr, nullptr);
  if (size_needed <= 0) return {};
  std::string result(size_needed, 0);
  WideCharToMultiByte(CP_UTF8, 0, wstr.data(), static_cast<int>(wstr.size()),
                      result.data(), size_needed, nullptr, nullptr);
  return result;
}

std::wstring Utf8ToWide(const std::string& str) {
  if (str.empty()) return {};
  int size_needed = MultiByteToWideChar(
      CP_UTF8, 0, str.data(), static_cast<int>(str.size()), nullptr, 0);
  if (size_needed <= 0) return {};
  std::wstring result(size_needed, 0);
  MultiByteToWideChar(CP_UTF8, 0, str.data(), static_cast<int>(str.size()),
                      result.data(), size_needed);
  return result;
}

std::optional<std::string> ShowShellOpenDialog(
    HWND owner, bool pick_folder, const std::string& ext_hint = "torrent",
    bool is_english = false) {
  IFileOpenDialog* dialog = nullptr;
  HRESULT hr = ::CoCreateInstance(CLSID_FileOpenDialog, nullptr,
                                  CLSCTX_INPROC_SERVER,
                                  IID_PPV_ARGS(&dialog));
  if (FAILED(hr) || !dialog) {
    return std::nullopt;
  }

  DWORD options = 0;
  dialog->GetOptions(&options);
  options |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
  if (pick_folder) {
    options |= FOS_PICKFOLDERS;
  } else if (ext_hint == "json") {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"JSON files (*.json)" : L"Pliki JSON (*.json)",
         L"*.json"},
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(2, filters);
    dialog->SetFileTypeIndex(1);
  } else if (ext_hint == "torrent") {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"BitTorrent files (*.torrent)"
                    : L"Pliki BitTorrent (*.torrent)",
         L"*.torrent"},
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(2, filters);
    dialog->SetFileTypeIndex(1);
  } else {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(1, filters);
    dialog->SetFileTypeIndex(1);
  }
  dialog->SetOptions(options);

  std::optional<std::string> chosen;
  if (SUCCEEDED(dialog->Show(owner))) {
    IShellItem* item = nullptr;
    if (SUCCEEDED(dialog->GetResult(&item)) && item) {
      PWSTR raw_path = nullptr;
      if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &raw_path)) &&
          raw_path) {
        chosen = WideToUtf8(std::wstring(raw_path));
        ::CoTaskMemFree(raw_path);
      }
      item->Release();
    }
  }
  dialog->Release();
  return chosen;
}

std::optional<std::string> ShowShellSaveDialog(
    HWND owner, const std::string& default_name,
    const std::string& ext_hint, bool is_english = false) {
  IFileSaveDialog* dialog = nullptr;
  HRESULT hr = ::CoCreateInstance(CLSID_FileSaveDialog, nullptr,
                                  CLSCTX_INPROC_SERVER,
                                  IID_PPV_ARGS(&dialog));
  if (FAILED(hr) || !dialog) {
    return std::nullopt;
  }

  DWORD options = 0;
  dialog->GetOptions(&options);
  options |= FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST;
  dialog->SetOptions(options);

  if (!default_name.empty()) {
    dialog->SetFileName(Utf8ToWide(default_name).c_str());
  }
  if (ext_hint == "log") {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"Log files (*.log)" : L"Pliki logu (*.log)", L"*.log"},
        {is_english ? L"Text files (*.txt)" : L"Pliki tekstowe (*.txt)",
         L"*.txt"},
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(3, filters);
    dialog->SetDefaultExtension(L"log");
  } else if (ext_hint == "json") {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"JSON files (*.json)" : L"Pliki JSON (*.json)",
         L"*.json"},
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(2, filters);
    dialog->SetDefaultExtension(L"json");
  } else {
    COMDLG_FILTERSPEC filters[] = {
        {is_english ? L"BitTorrent files (*.torrent)"
                    : L"Pliki BitTorrent (*.torrent)",
         L"*.torrent"},
        {is_english ? L"All files (*.*)" : L"Wszystkie pliki (*.*)", L"*.*"},
    };
    dialog->SetFileTypes(2, filters);
    dialog->SetDefaultExtension(L"torrent");
  }
  dialog->SetFileTypeIndex(1);

  std::optional<std::string> chosen;
  if (SUCCEEDED(dialog->Show(owner))) {
    IShellItem* item = nullptr;
    if (SUCCEEDED(dialog->GetResult(&item)) && item) {
      PWSTR raw_path = nullptr;
      if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &raw_path)) &&
          raw_path) {
        chosen = WideToUtf8(std::wstring(raw_path));
        ::CoTaskMemFree(raw_path);
      }
      item->Release();
    }
  }
  dialog->Release();
  return chosen;
}

bool WriteRegistryString(HKEY root, const std::wstring& subkey,
                         const std::wstring& value_name,
                         const std::wstring& data) {
  HKEY key = nullptr;
  LONG rc = ::RegCreateKeyExW(root, subkey.c_str(), 0, nullptr,
                              REG_OPTION_NON_VOLATILE, KEY_WRITE, nullptr, &key,
                              nullptr);
  if (rc != ERROR_SUCCESS || !key) {
    return false;
  }
  const wchar_t* vname = value_name.empty() ? nullptr : value_name.c_str();
  DWORD byte_len = static_cast<DWORD>((data.size() + 1) * sizeof(wchar_t));
  rc = ::RegSetValueExW(key, vname, 0, REG_SZ,
                        reinterpret_cast<const BYTE*>(data.c_str()),
                        byte_len);
  ::RegCloseKey(key);
  return rc == ERROR_SUCCESS;
}

bool RegisterUserAssociations() {
  wchar_t exe_buf[MAX_PATH] = {};
  DWORD len = ::GetModuleFileNameW(nullptr, exe_buf, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) {
    return false;
  }
  std::wstring exe_path(exe_buf, len);
  std::wstring cmd_open = L"\"" + exe_path + L"\" \"%1\"";
  std::wstring icon_loc = exe_path + L",0";

  int failures = 0;
  auto write_reg = [&](const std::wstring& subkey, const std::wstring& name,
                       const std::wstring& value) {
    if (!WriteRegistryString(HKEY_CURRENT_USER, subkey, name, value)) {
      ++failures;
    }
  };
  write_reg(L"Software\\Classes\\.torrent", L"", L"TurboTorrent.File");
  write_reg(L"Software\\Classes\\TurboTorrent.File", L"",
            L"TurboTorrent Torrent File");
  write_reg(L"Software\\Classes\\TurboTorrent.File\\DefaultIcon", L"",
            icon_loc);
  write_reg(L"Software\\Classes\\TurboTorrent.File\\shell\\open\\command", L"",
            cmd_open);

  write_reg(L"Software\\Classes\\magnet", L"", L"URL:Magnet Protocol");
  write_reg(L"Software\\Classes\\magnet", L"URL Protocol", L"");
  write_reg(L"Software\\Classes\\magnet\\DefaultIcon", L"", icon_loc);
  write_reg(L"Software\\Classes\\magnet\\shell\\open\\command", L"", cmd_open);

  ::SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, nullptr, nullptr);
  return failures == 0;
}

bool GetAutostartEnabled() {
  HKEY key = nullptr;
  LONG rc = ::RegOpenKeyExW(
      HKEY_CURRENT_USER,
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      0, KEY_READ, &key);
  if (rc != ERROR_SUCCESS || !key) {
    return false;
  }
  DWORD type = 0;
  DWORD size = 0;
  rc = ::RegQueryValueExW(key, L"TurboTorrent", nullptr, &type, nullptr, &size);
  ::RegCloseKey(key);
  return rc == ERROR_SUCCESS && size > 0;
}

bool SetAutostartEnabled(bool enabled, bool minimized) {
  if (!enabled) {
    HKEY key = nullptr;
    LONG rc = ::RegOpenKeyExW(
        HKEY_CURRENT_USER,
        L"Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        0, KEY_WRITE, &key);
    if (rc != ERROR_SUCCESS || !key) {
      return true;
    }
    LONG del_rc = ::RegDeleteValueW(key, L"TurboTorrent");
    ::RegCloseKey(key);
    return del_rc == ERROR_SUCCESS || del_rc == ERROR_FILE_NOT_FOUND;
  }
  wchar_t exe_buf[MAX_PATH] = {};
  DWORD len = ::GetModuleFileNameW(nullptr, exe_buf, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) {
    return false;
  }
  std::wstring cmd = L"\"" + std::wstring(exe_buf, len) + L"\"";
  if (minimized) {
    cmd += L" --minimized";
  }
  return WriteRegistryString(
      HKEY_CURRENT_USER,
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      L"TurboTorrent", cmd);
}

bool OpenPathInExplorer(const std::string& utf8_path) {
  if (utf8_path.empty()) return false;
  std::wstring wpath = Utf8ToWide(utf8_path);
  DWORD attrs = ::GetFileAttributesW(wpath.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) {
    return false;
  }
  if ((attrs & FILE_ATTRIBUTE_DIRECTORY) != 0) {
    HINSTANCE res = ::ShellExecuteW(nullptr, L"open", L"explorer.exe",
                                    (L"\"" + wpath + L"\"").c_str(),
                                    nullptr, SW_SHOWNORMAL);
    return reinterpret_cast<INT_PTR>(res) > 32;
  }
  HINSTANCE res = ::ShellExecuteW(nullptr, L"open", L"explorer.exe",
                                  (L"/select,\"" + wpath + L"\"").c_str(),
                                  nullptr, SW_SHOWNORMAL);
  return reinterpret_cast<INT_PTR>(res) > 32;
}
}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

void FlutterWindow::InitTrayIcon(HWND hwnd) {
  if (tray_added_) return;
  tray_nid_ = {};
  tray_nid_.cbSize = sizeof(NOTIFYICONDATAW);
  tray_nid_.hWnd = hwnd;
  tray_nid_.uID = kTrayIconId;
  tray_nid_.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
  tray_nid_.uCallbackMessage = kTrayCallbackMsg;
  HICON hicon = ::LoadIconW(::GetModuleHandleW(nullptr),
                            MAKEINTRESOURCEW(IDI_APP_ICON));
  if (!hicon) {
    hicon = ::LoadIconW(nullptr, IDI_APPLICATION);
  }
  tray_nid_.hIcon = hicon;
  wcsncpy_s(tray_nid_.szTip, L"TurboTorrent", _TRUNCATE);
  tray_added_ = ::Shell_NotifyIconW(NIM_ADD, &tray_nid_) == TRUE;
}

void FlutterWindow::RemoveTrayIcon() {
  if (!tray_added_) return;
  ::Shell_NotifyIconW(NIM_DELETE, &tray_nid_);
  tray_added_ = false;
}

void FlutterWindow::RestoreFromTray(HWND hwnd) {
  ::ShowWindow(hwnd, SW_SHOW);
  if (::IsIconic(hwnd)) {
    ::ShowWindow(hwnd, SW_RESTORE);
  }
  ::SetForegroundWindow(hwnd);
}

void FlutterWindow::ShowTrayMenu(HWND hwnd) {
  HMENU menu = ::CreatePopupMenu();
  if (!menu) return;
  ::AppendMenuW(menu, MF_STRING, kMenuOpen,
                is_english_ ? L"Open TurboTorrent" : L"Otwórz TurboTorrent");
  ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  ::AppendMenuW(menu, MF_STRING, kMenuPauseAll,
                is_english_ ? L"Pause all" : L"Wstrzymaj wszystkie");
  ::AppendMenuW(menu, MF_STRING, kMenuResumeAll,
                is_english_ ? L"Resume all" : L"Wznów wszystkie");
  ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  ::AppendMenuW(menu, MF_STRING, kMenuExit,
                is_english_ ? L"Exit" : L"Zakończ");

  POINT pt{};
  ::GetCursorPos(&pt);
  ::SetForegroundWindow(hwnd);
  UINT cmd = ::TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y,
                              0, hwnd, nullptr);
  ::DestroyMenu(menu);

  if (cmd == kMenuOpen) {
    RestoreFromTray(hwnd);
  } else if (cmd == kMenuPauseAll && window_channel_) {
    window_channel_->InvokeMethod(
        "onTrayAction",
        std::make_unique<flutter::EncodableValue>(std::string("pause_all")));
  } else if (cmd == kMenuResumeAll && window_channel_) {
    window_channel_->InvokeMethod(
        "onTrayAction",
        std::make_unique<flutter::EncodableValue>(std::string("resume_all")));
  } else if (cmd == kMenuExit) {
    if (window_channel_) {
      window_channel_->InvokeMethod(
          "onWindowClose", std::make_unique<flutter::EncodableValue>());
    } else {
      prevent_close_ = false;
      ::DestroyWindow(hwnd);
    }
  }
}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  HWND init_hwnd = GetHandle();
  COLORREF cap_col = RGB(0x00, 0x00, 0x00);
  has_dwm_caption_color_ = SUCCEEDED(::DwmSetWindowAttribute(
      init_hwnd, DWMWA_CAPTION_COLOR, &cap_col, sizeof(cap_col)));
  ::SetWindowPos(init_hwnd, nullptr, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE |
                     SWP_FRAMECHANGED);

  RECT frame = GetClientArea();
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  ::DragAcceptFiles(init_hwnd, TRUE);
  InitTrayIcon(init_hwnd);
  last_maximized_ = (::IsZoomed(init_hwnd) == TRUE);

  if (SUCCEEDED(::CoCreateInstance(CLSID_TaskbarList, nullptr,
                                   CLSCTX_INPROC_SERVER,
                                   IID_PPV_ARGS(&taskbar_list_))) &&
      taskbar_list_) {
    taskbar_list_->HrInit();
  }

  window_channel_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "turbotorrent/window",
          &flutter::StandardMethodCodec::GetInstance());

  window_channel_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& call,
             std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
                 result) {
        HWND target_hwnd = GetHandle();
        const std::string& method = call.method_name();
        if (method == "configure") {
          if (const auto* map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            int w = 1240;
            int h = 800;
            bool center = true;
            if (auto it = map->find(flutter::EncodableValue("width"));
                it != map->end()) {
              if (const int* v = std::get_if<int>(&it->second)) w = *v;
            }
            if (auto it = map->find(flutter::EncodableValue("height"));
                it != map->end()) {
              if (const int* v = std::get_if<int>(&it->second)) h = *v;
            }
            if (auto it = map->find(flutter::EncodableValue("minWidth"));
                it != map->end()) {
              if (const int* v = std::get_if<int>(&it->second)) min_width_ = *v;
            }
            if (auto it = map->find(flutter::EncodableValue("minHeight"));
                it != map->end()) {
              if (const int* v = std::get_if<int>(&it->second))
                min_height_ = *v;
            }
            if (auto it = map->find(flutter::EncodableValue("center"));
                it != map->end()) {
              if (const bool* v = std::get_if<bool>(&it->second)) center = *v;
            }
            if (auto it = map->find(flutter::EncodableValue("title"));
                it != map->end()) {
              if (const auto* s = std::get_if<std::string>(&it->second)) {
                std::wstring ws = Utf8ToWide(*s);
                ::SetWindowTextW(target_hwnd, ws.c_str());
              }
            }
            int x = 60;
            int y = 60;
            if (center) {
              int screen_w = ::GetSystemMetrics(SM_CXSCREEN);
              int screen_h = ::GetSystemMetrics(SM_CYSCREEN);
              x = (std::max)(0, (screen_w - w) / 2);
              y = (std::max)(0, (screen_h - h) / 2);
            }
            ::SetWindowPos(target_hwnd, nullptr, x, y, w, h,
                           SWP_NOZORDER | SWP_NOACTIVATE);
          }
          result->Success();
        } else if (method == "setPreventClose") {
          if (const bool* p = std::get_if<bool>(call.arguments())) {
            prevent_close_ = *p;
          }
          result->Success();
        } else if (method == "setMinimizeToTray") {
          if (const bool* p = std::get_if<bool>(call.arguments())) {
            minimize_to_tray_ = *p;
          }
          result->Success();
        } else if (method == "setLocale") {
          if (const std::string* s = std::get_if<std::string>(call.arguments())) {
            is_english_ = (*s == "en" || *s == "EN");
          }
          result->Success();
        } else if (method == "show") {
          RestoreFromTray(target_hwnd);
          result->Success();
        } else if (method == "focus") {
          ::SetForegroundWindow(target_hwnd);
          result->Success();
        } else if (method == "destroy") {
          prevent_close_ = false;
          RemoveTrayIcon();
          ::DestroyWindow(target_hwnd);
          result->Success();
        } else if (method == "pickFile") {
          std::string ext_hint = "all";
          if (const auto* pick_map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            auto ext_it = pick_map->find(flutter::EncodableValue("extensions"));
            if (ext_it != pick_map->end()) {
              if (const auto* ext_list =
                      std::get_if<flutter::EncodableList>(&ext_it->second);
                  ext_list != nullptr && !ext_list->empty()) {
                if (const auto* s = std::get_if<std::string>(&(*ext_list)[0])) {
                  ext_hint = *s;
                }
              }
            }
          }
          auto chosen =
              ShowShellOpenDialog(target_hwnd, false, ext_hint, is_english_);
          if (chosen.has_value()) {
            result->Success(flutter::EncodableValue(*chosen));
          } else {
            result->Success(flutter::EncodableValue());
          }
        } else if (method == "pickDirectory") {
          auto chosen = ShowShellOpenDialog(target_hwnd, true, "", is_english_);
          if (chosen.has_value()) {
            result->Success(flutter::EncodableValue(*chosen));
          } else {
            result->Success(flutter::EncodableValue());
          }
        } else if (method == "saveFile") {
          std::string default_name = is_english_ ? "new.torrent" : "nowy.torrent";
          std::string ext_hint = "torrent";
          if (const auto* save_map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            auto fn_it = save_map->find(flutter::EncodableValue("fileName"));
            if (fn_it != save_map->end()) {
              if (const auto* s = std::get_if<std::string>(&fn_it->second)) {
                default_name = *s;
              }
            }
            auto ext_it = save_map->find(flutter::EncodableValue("ext"));
            if (ext_it != save_map->end()) {
              if (const auto* s = std::get_if<std::string>(&ext_it->second)) {
                ext_hint = *s;
              }
            }
          }
          auto chosen = ShowShellSaveDialog(target_hwnd, default_name, ext_hint,
                                            is_english_);
          if (chosen.has_value()) {
            result->Success(flutter::EncodableValue(*chosen));
          } else {
            result->Success(flutter::EncodableValue());
          }
        } else if (method == "getInitialArgs") {
          flutter::EncodableList list;
          for (const auto& arg : project_.dart_entrypoint_arguments()) {
            list.emplace_back(arg);
          }
          result->Success(flutter::EncodableValue(std::move(list)));
        } else if (method == "setTaskbarProgress") {
          if (taskbar_list_) {
            if (const auto* map =
                    std::get_if<flutter::EncodableMap>(call.arguments())) {
              bool active = false;
              bool paused = false;
              double prog = 0.0;
              if (auto it = map->find(flutter::EncodableValue("active"));
                  it != map->end()) {
                if (const bool* v = std::get_if<bool>(&it->second)) active = *v;
              }
              if (auto it = map->find(flutter::EncodableValue("paused"));
                  it != map->end()) {
                if (const bool* v = std::get_if<bool>(&it->second)) paused = *v;
              }
              if (auto it = map->find(flutter::EncodableValue("progress"));
                  it != map->end()) {
                if (const double* v = std::get_if<double>(&it->second)) {
                  prog = *v;
                }
              }
              if (!active) {
                taskbar_list_->SetProgressState(target_hwnd, TBPF_NOPROGRESS);
              } else {
                taskbar_list_->SetProgressState(
                    target_hwnd, paused ? TBPF_PAUSED : TBPF_NORMAL);
                ULONGLONG val = static_cast<ULONGLONG>(
                    std::clamp(prog, 0.0, 1.0) * 1000.0);
                taskbar_list_->SetProgressValue(target_hwnd, val, 1000);
              }
            }
          }
          result->Success();
        } else if (method == "showNotification") {
          if (tray_added_) {
            if (const auto* map =
                    std::get_if<flutter::EncodableMap>(call.arguments())) {
              std::string title = "TurboTorrent";
              std::string body;
              if (auto it = map->find(flutter::EncodableValue("title"));
                  it != map->end()) {
                if (const auto* s = std::get_if<std::string>(&it->second)) {
                  title = *s;
                }
              }
              if (auto it = map->find(flutter::EncodableValue("body"));
                  it != map->end()) {
                if (const auto* s = std::get_if<std::string>(&it->second)) {
                  body = *s;
                }
              }
              tray_nid_.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
              tray_nid_.dwInfoFlags = NIIF_INFO;
              std::wstring wtitle = Utf8ToWide(title);
              std::wstring wbody = Utf8ToWide(body);
              wcsncpy_s(tray_nid_.szInfoTitle, wtitle.c_str(), _TRUNCATE);
              wcsncpy_s(tray_nid_.szInfo, wbody.c_str(), _TRUNCATE);
              ::Shell_NotifyIconW(NIM_MODIFY, &tray_nid_);
            }
          }
          result->Success();
        } else if (method == "registerAssociations") {
          bool ok = RegisterUserAssociations();
          result->Success(flutter::EncodableValue(ok));
        } else if (method == "getAutostart") {
          result->Success(flutter::EncodableValue(GetAutostartEnabled()));
        } else if (method == "setAutostart") {
          bool enable_auto = false;
          bool minimized_auto = false;
          if (const auto* auto_map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            if (auto it = auto_map->find(flutter::EncodableValue("enabled"));
                it != auto_map->end()) {
              if (const bool* v = std::get_if<bool>(&it->second)) {
                enable_auto = *v;
              }
            }
            if (auto it = auto_map->find(flutter::EncodableValue("minimized"));
                it != auto_map->end()) {
              if (const bool* v = std::get_if<bool>(&it->second)) {
                minimized_auto = *v;
              }
            }
          }
          bool ok = SetAutostartEnabled(enable_auto, minimized_auto);
          result->Success(flutter::EncodableValue(ok));
        } else if (method == "openInExplorer") {
          std::string exp_path;
          if (const auto* exp_map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            if (auto it = exp_map->find(flutter::EncodableValue("path"));
                it != exp_map->end()) {
              if (const auto* s = std::get_if<std::string>(&it->second)) {
                exp_path = *s;
              }
            }
          }
          bool ok = OpenPathInExplorer(exp_path);
          result->Success(flutter::EncodableValue(ok));
        } else if (method == "startDragging") {
          ::ReleaseCapture();
          POINT pt{};
          ::GetCursorPos(&pt);
          ::PostMessageW(target_hwnd, WM_NCLBUTTONDOWN, HTCAPTION,
                         MAKELPARAM(pt.x, pt.y));
          result->Success();
        } else if (method == "startResizingTop") {
          if (!::IsZoomed(target_hwnd)) {
            ::ReleaseCapture();
            POINT pt{};
            ::GetCursorPos(&pt);
            ::PostMessageW(target_hwnd, WM_NCLBUTTONDOWN, HTTOP,
                           MAKELPARAM(pt.x, pt.y));
          }
          result->Success();
        } else if (method == "showSystemMenu") {
          HMENU sys_menu = ::GetSystemMenu(target_hwnd, FALSE);
          if (sys_menu) {
            const bool zoomed = (::IsZoomed(target_hwnd) == TRUE);
            MENUITEMINFOW mii{};
            mii.cbSize = sizeof(mii);
            mii.fMask = MIIM_STATE;

            mii.fState = zoomed ? MFS_ENABLED : MFS_GRAYED;
            ::SetMenuItemInfoW(sys_menu, SC_RESTORE, FALSE, &mii);

            mii.fState = zoomed ? MFS_GRAYED : MFS_ENABLED;
            ::SetMenuItemInfoW(sys_menu, SC_MOVE, FALSE, &mii);
            ::SetMenuItemInfoW(sys_menu, SC_SIZE, FALSE, &mii);
            ::SetMenuItemInfoW(sys_menu, SC_MAXIMIZE, FALSE, &mii);

            POINT pt{};
            ::GetCursorPos(&pt);
            ::SetForegroundWindow(target_hwnd);
            UINT cmd = static_cast<UINT>(::TrackPopupMenu(
                sys_menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0,
                target_hwnd, nullptr));
            if (cmd != 0) {
              ::PostMessageW(target_hwnd, WM_SYSCOMMAND, cmd, 0);
            }
          }
          result->Success();
        } else if (method == "minimize") {
          ::ShowWindow(target_hwnd, SW_MINIMIZE);
          result->Success();
        } else if (method == "toggleMaximize") {
          if (::IsZoomed(target_hwnd)) {
            ::ShowWindow(target_hwnd, SW_RESTORE);
          } else {
            ::ShowWindow(target_hwnd, SW_MAXIMIZE);
          }
          result->Success(
              flutter::EncodableValue(::IsZoomed(target_hwnd) == TRUE));
        } else if (method == "isMaximized") {
          result->Success(
              flutter::EncodableValue(::IsZoomed(target_hwnd) == TRUE));
        } else if (method == "close") {
          ::PostMessageW(target_hwnd, WM_CLOSE, 0, 0);
          result->Success();
        } else {
          result->NotImplemented();
        }
      });

  bool start_minimized = false;
  for (const auto& arg : project_.dart_entrypoint_arguments()) {
    if (arg == "--minimized") {
      start_minimized = true;
      break;
    }
  }
  flutter_controller_->engine()->SetNextFrameCallback([this, start_minimized]() {
    if (!start_minimized) {
      this->Show();
    }
  });
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  RemoveTrayIcon();
  if (taskbar_list_) {
    taskbar_list_->Release();
    taskbar_list_ = nullptr;
  }
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }
  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  if (message == WM_NCCALCSIZE && wparam == TRUE) {
    auto* params = reinterpret_cast<NCCALCSIZE_PARAMS*>(lparam);
    LONG original_top = params->rgrc[0].top;
    LRESULT def_res = ::DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam);
    if (def_res != 0) {
      return def_res;
    }
    if (::IsZoomed(hwnd)) {
      HMONITOR monitor =
          ::MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
      MONITORINFO mi{};
      mi.cbSize = sizeof(mi);
      if (::GetMonitorInfoW(monitor, &mi)) {
        params->rgrc[0].top = mi.rcWork.top;
      }
    } else {
      params->rgrc[0].top = original_top + (has_dwm_caption_color_ ? 1 : 0);
    }
    return 0;
  }

  if (message == WM_SIZE) {
    bool maximized = (::IsZoomed(hwnd) == TRUE);
    if (maximized != last_maximized_) {
      last_maximized_ = maximized;
      if (window_channel_) {
        window_channel_->InvokeMethod(
            "onWindowMaximizeChanged",
            std::make_unique<flutter::EncodableValue>(maximized));
      }
    }
  }

  if (message == WM_QUERYENDSESSION) {
    return TRUE;
  }

  if (message == WM_ENDSESSION && wparam == TRUE) {
    RemoveTrayIcon();
    if (window_channel_) {
      window_channel_->InvokeMethod("onWindowClose",
                                    std::make_unique<flutter::EncodableValue>());
    }
    return 0;
  }

  if (message == WM_CLOSE) {
    if (minimize_to_tray_) {
      ::ShowWindow(hwnd, SW_HIDE);
      return 0;
    }
    if (prevent_close_ && window_channel_) {
      window_channel_->InvokeMethod("onWindowClose",
                                    std::make_unique<flutter::EncodableValue>());
      return 0;
    }
  }

  if (message == kTrayCallbackMsg) {
    if (lparam == WM_LBUTTONUP || lparam == WM_LBUTTONDBLCLK) {
      RestoreFromTray(hwnd);
      return 0;
    }
    if (lparam == WM_RBUTTONUP || lparam == WM_CONTEXTMENU) {
      ShowTrayMenu(hwnd);
      return 0;
    }
  }

  if (message == WM_COPYDATA) {
    const auto* cds = reinterpret_cast<const COPYDATASTRUCT*>(lparam);
    if (cds && cds->dwData == kCopyDataMagic && cds->lpData &&
        cds->cbData > 0 && window_channel_) {
      std::string arg(reinterpret_cast<const char*>(cds->lpData), cds->cbData);
      RestoreFromTray(hwnd);
      window_channel_->InvokeMethod(
          "onLaunchArg",
          std::make_unique<flutter::EncodableValue>(std::move(arg)));
      return TRUE;
    }
  }

  if (message == WM_GETMINMAXINFO) {
    auto* info = reinterpret_cast<MINMAXINFO*>(lparam);
    info->ptMinTrackSize.x = min_width_;
    info->ptMinTrackSize.y = min_height_;
    return 0;
  }

  if (message == WM_DROPFILES) {
    HDROP hdrop = reinterpret_cast<HDROP>(wparam);
    UINT count = ::DragQueryFileW(hdrop, 0xFFFFFFFF, nullptr, 0);
    flutter::EncodableList files;
    for (UINT i = 0; i < count; ++i) {
      UINT len = ::DragQueryFileW(hdrop, i, nullptr, 0);
      if (len > 0) {
        std::wstring buffer(len + 1, L'\0');
        ::DragQueryFileW(hdrop, i, buffer.data(), len + 1);
        buffer.resize(len);
        files.emplace_back(WideToUtf8(buffer));
      }
    }
    ::DragFinish(hdrop);
    if (window_channel_ && !files.empty()) {
      window_channel_->InvokeMethod(
          "onFilesDropped",
          std::make_unique<flutter::EncodableValue>(std::move(files)));
    }
    return 0;
  }

  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
