#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <string>
#include <vector>

#include "flutter_window.h"
#include "utils.h"

static constexpr ULONG_PTR kTurboTorrentCopyDataMagic = 0x54544F52;

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  std::vector<std::string> command_line_arguments = GetCommandLineArguments();

  // Single-instance guard: forward .torrent / magnet: arguments to active window
  HANDLE single_mutex = ::CreateMutexW(
      nullptr, TRUE, L"Local\\TurboTorrentSingleInstanceMutex");
  if (single_mutex != nullptr && ::GetLastError() == ERROR_ALREADY_EXISTS) {
    HWND existing = ::FindWindowW(L"FLUTTER_RUNNER_WIN32_WINDOW", L"TurboTorrent");
    if (existing != nullptr) {
      ::ShowWindow(existing, SW_SHOW);
      ::ShowWindow(existing, SW_RESTORE);
      ::SetForegroundWindow(existing);

      if (!command_line_arguments.empty()) {
        const std::string& arg = command_line_arguments.front();
        COPYDATASTRUCT cds{};
        cds.dwData = kTurboTorrentCopyDataMagic;
        cds.cbData = static_cast<DWORD>(arg.size());
        cds.lpData = const_cast<char*>(arg.data());
        ::SendMessageW(existing, WM_COPYDATA, 0,
                       reinterpret_cast<LPARAM>(&cds));
      }
    }
    ::CloseHandle(single_mutex);
    return EXIT_SUCCESS;
  }

  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");
  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1240, 800);
  if (!window.Create(L"TurboTorrent", origin, size)) {
    if (single_mutex != nullptr) {
      ::ReleaseMutex(single_mutex);
      ::CloseHandle(single_mutex);
    }
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  if (single_mutex != nullptr) {
    ::ReleaseMutex(single_mutex);
    ::CloseHandle(single_mutex);
  }
  return EXIT_SUCCESS;
}
