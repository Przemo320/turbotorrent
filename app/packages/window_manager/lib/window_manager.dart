import 'package:flutter/services.dart';

class WindowOptions {
  final Size? size;
  final Size? minimumSize;
  final bool? center;
  final Color? backgroundColor;
  final bool? skipTaskbar;
  final String? title;

  const WindowOptions({
    this.size,
    this.minimumSize,
    this.center,
    this.backgroundColor,
    this.skipTaskbar,
    this.title,
  });
}

mixin WindowListener {
  void onWindowClose() {}
  void onFilesDropped(List<String> paths) {}
  void onLaunchArg(String arg) {}
  void onTrayAction(String action) {}
  void onWindowMaximizeChanged(bool isMaximized) {}
}

class WindowManager {
  WindowManager._() {
    _channel.setMethodCallHandler(_handleMethodCall);
  }

  static final WindowManager instance = WindowManager._();
  static const MethodChannel _channel = MethodChannel('turbotorrent/window');

  final List<WindowListener> _listeners = <WindowListener>[];

  Future<dynamic> _handleMethodCall(MethodCall call) async {
    switch (call.method) {
      case 'onWindowClose':
        for (final listener in List<WindowListener>.from(_listeners)) {
          listener.onWindowClose();
        }
        break;
      case 'onFilesDropped':
        final raw = (call.arguments as List<dynamic>?) ?? const [];
        final paths = raw.map((e) => e.toString()).toList();
        for (final listener in List<WindowListener>.from(_listeners)) {
          listener.onFilesDropped(paths);
        }
        break;
      case 'onLaunchArg':
        final arg = call.arguments?.toString() ?? '';
        if (arg.isNotEmpty) {
          for (final listener in List<WindowListener>.from(_listeners)) {
            listener.onLaunchArg(arg);
          }
        }
        break;
      case 'onTrayAction':
        final action = call.arguments?.toString() ?? '';
        if (action.isNotEmpty) {
          for (final listener in List<WindowListener>.from(_listeners)) {
            listener.onTrayAction(action);
          }
        }
        break;
      case 'onWindowMaximizeChanged':
        final maximized = call.arguments == true;
        for (final listener in List<WindowListener>.from(_listeners)) {
          listener.onWindowMaximizeChanged(maximized);
        }
        break;
    }
  }

  void addListener(WindowListener listener) {
    if (!_listeners.contains(listener)) {
      _listeners.add(listener);
    }
  }

  void removeListener(WindowListener listener) {
    _listeners.remove(listener);
  }

  Future<void> ensureInitialized() async {}

  Future<void> waitUntilReadyToShow(
    WindowOptions options,
    Future<void> Function() callback,
  ) async {
    try {
      await _channel.invokeMethod<void>('configure', {
        if (options.size != null) 'width': options.size!.width.round(),
        if (options.size != null) 'height': options.size!.height.round(),
        if (options.minimumSize != null)
          'minWidth': options.minimumSize!.width.round(),
        if (options.minimumSize != null)
          'minHeight': options.minimumSize!.height.round(),
        if (options.center != null) 'center': options.center,
        if (options.title != null) 'title': options.title,
      });
    } catch (_) {}
    await callback();
  }

  Future<void> setPreventClose(bool prevent) async {
    try {
      await _channel.invokeMethod<void>('setPreventClose', prevent);
    } catch (_) {}
  }

  Future<void> setMinimizeToTray(bool minimize) async {
    try {
      await _channel.invokeMethod<void>('setMinimizeToTray', minimize);
    } catch (_) {}
  }

  Future<List<String>> getInitialArgs() async {
    try {
      final raw = await _channel.invokeMethod<List<dynamic>>('getInitialArgs');
      return raw?.map((e) => e.toString()).toList() ?? const [];
    } catch (_) {
      return const [];
    }
  }

  Future<void> setTaskbarProgress({
    required bool active,
    required double progress,
    bool paused = false,
  }) async {
    try {
      await _channel.invokeMethod<void>('setTaskbarProgress', {
        'active': active,
        'progress': progress,
        'paused': paused,
      });
    } catch (_) {}
  }

  Future<void> showNotification({
    required String title,
    required String body,
  }) async {
    try {
      await _channel.invokeMethod<void>('showNotification', {
        'title': title,
        'body': body,
      });
    } catch (_) {}
  }

  Future<bool> registerAssociations() async {
    try {
      final ok = await _channel.invokeMethod<bool>('registerAssociations');
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> getAutostart() async {
    try {
      final ok = await _channel.invokeMethod<bool>('getAutostart');
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> setAutostart(bool enabled, {bool minimized = false}) async {
    try {
      final ok = await _channel.invokeMethod<bool>('setAutostart', {
        'enabled': enabled,
        'minimized': minimized,
      });
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> openInExplorer(String path) async {
    try {
      final ok = await _channel.invokeMethod<bool>('openInExplorer', {
        'path': path,
      });
      return ok ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<void> show() async {
    try {
      await _channel.invokeMethod<void>('show');
    } catch (_) {}
  }

  Future<void> setLocale(String languageCode) async {
    try {
      await _channel.invokeMethod<void>('setLocale', languageCode);
    } catch (_) {}
  }

  Future<void> focus() async {
    try {
      await _channel.invokeMethod<void>('focus');
    } catch (_) {}
  }

  Future<void> destroy() async {
    try {
      await _channel.invokeMethod<void>('destroy');
    } catch (_) {}
  }

  Future<void> startDragging() async {
    try {
      await _channel.invokeMethod<void>('startDragging');
    } catch (_) {}
  }

  Future<void> startResizingTop() async {
    try {
      await _channel.invokeMethod<void>('startResizingTop');
    } catch (_) {}
  }

  Future<void> showSystemMenu() async {
    try {
      await _channel.invokeMethod<void>('showSystemMenu');
    } catch (_) {}
  }

  Future<void> minimize() async {
    try {
      await _channel.invokeMethod<void>('minimize');
    } catch (_) {}
  }

  Future<bool> toggleMaximize() async {
    try {
      final res = await _channel.invokeMethod<bool>('toggleMaximize');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> isMaximized() async {
    try {
      final res = await _channel.invokeMethod<bool>('isMaximized');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<void> close() async {
    try {
      await _channel.invokeMethod<void>('close');
    } catch (_) {}
  }
}

final WindowManager windowManager = WindowManager.instance;
