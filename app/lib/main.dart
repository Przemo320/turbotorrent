import 'dart:async';
import 'dart:io';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:window_manager/window_manager.dart';

import 'daemon_manager.dart';
import 'l10n/app_localizations.dart';
import 'splash_screen.dart';
import 'state/app_controller.dart';
import 'theme.dart';
import 'views/diagnostics_view.dart';
import 'views/rss_view.dart';
import 'views/search_view.dart';
import 'views/settings_view.dart';
import 'views/torrent_list_view.dart';
import 'widgets/background_bubbles.dart';
import 'widgets/bottom_status_bar.dart';
import 'widgets/dialogs.dart';
import 'widgets/top_toolbar.dart';
import 'window_bar.dart';

export 'widgets/background_bubbles.dart';

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();

  final startMinimized =
      args.any((a) => a.trim().toLowerCase() == '--minimized');

  if (Platform.isWindows) {
    await windowManager.ensureInitialized();
    const windowOptions = WindowOptions(
      size: Size(1240, 800),
      minimumSize: Size(960, 640),
      center: true,
      backgroundColor: kBackgroundColor,
      skipTaskbar: false,
      title: 'TurboTorrent',
    );
    await windowManager.waitUntilReadyToShow(windowOptions, () async {
      await windowManager.setPreventClose(true);
      if (!startMinimized) {
        await windowManager.show();
        await windowManager.focus();
      }
    });
  }

  runApp(const TurboTorrentApp());
}

class TurboTorrentApp extends StatelessWidget {
  final bool autoStartDaemon;

  static final ValueNotifier<Locale> localeNotifier =
      ValueNotifier<Locale>(const Locale('pl'));

  const TurboTorrentApp({
    super.key,
    this.autoStartDaemon = true,
  });

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<Locale>(
      valueListenable: localeNotifier,
      builder: (context, locale, _) {
        return MaterialApp(
          title: 'TurboTorrent',
          debugShowCheckedModeBanner: false,
          locale: locale,
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: const [
            AppLocalizations.delegate,
            GlobalMaterialLocalizations.delegate,
            GlobalWidgetsLocalizations.delegate,
            GlobalCupertinoLocalizations.delegate,
          ],
          theme: ThemeData(
            brightness: Brightness.dark,
            scaffoldBackgroundColor: kBackgroundColor,
            primaryColor: kPrimaryColor,
            colorScheme: const ColorScheme.dark(
              primary: kPrimaryColor,
              secondary: kAccentGlow,
              surface: kSurfaceColor,
            ),
            snackBarTheme: SnackBarThemeData(
              backgroundColor: kSurfaceActive,
              contentTextStyle: const TextStyle(color: kTextPrimary),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(12),
                side: const BorderSide(color: kPrimaryColor),
              ),
              behavior: SnackBarBehavior.floating,
            ),
          ),
          home: SplashCurtain(autoStartDaemon: autoStartDaemon),
        );
      },
    );
  }
}

class MainAppScreen extends StatefulWidget {
  final bool enableDaemon;

  const MainAppScreen({
    super.key,
    this.enableDaemon = true,
  });

  @override
  State<MainAppScreen> createState() => _MainAppScreenState();
}

class _MainAppScreenState extends State<MainAppScreen>
    with WidgetsBindingObserver, WindowListener {
  late final AppController _controller;
  final TextEditingController _searchController = TextEditingController();
  final FocusNode _searchFocusNode = FocusNode();
  final FocusNode _rootFocusNode = FocusNode();
  AppLifecycleListener? _lifecycleListener;

  @override
  void initState() {
    super.initState();
    _controller = AppController(enableDaemon: widget.enableDaemon);
    _controller.addListener(_onControllerChanged);

    WidgetsBinding.instance.addObserver(this);
    _lifecycleListener = AppLifecycleListener(
      onExitRequested: () async {
        await DaemonManager.instance.shutdown();
        return AppExitResponse.exit;
      },
    );

    if (Platform.isWindows) {
      windowManager.addListener(this);
      if (widget.enableDaemon) {
        windowManager.getInitialArgs().then((args) {
          for (final a in args) {
            _handleExternalLaunchArg(a);
          }
        });
      }
    }

    _controller.initialize();
  }

  void _onControllerChanged() {
    if (TurboTorrentApp.localeNotifier.value != _controller.locale) {
      TurboTorrentApp.localeNotifier.value = _controller.locale;
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _lifecycleListener?.dispose();
    if (Platform.isWindows) {
      windowManager.removeListener(this);
    }
    _controller.removeListener(_onControllerChanged);
    _controller.dispose();
    _searchController.dispose();
    _searchFocusNode.dispose();
    _rootFocusNode.dispose();
    super.dispose();
  }

  @override
  Future<void> onWindowClose() async {
    await DaemonManager.instance.shutdown();
    if (Platform.isWindows) {
      await windowManager.setPreventClose(false);
      await windowManager.destroy();
    }
  }

  @override
  void onFilesDropped(List<String> paths) {
    final torrents = paths
        .where((p) => p.toLowerCase().endsWith('.torrent'))
        .toList();
    if (torrents.isEmpty) return;
    Future<void>(() async {
      for (final p in torrents) {
        if (!mounted) break;
        await showAddTorrentDialog(context, _controller, prefilledTorrentPath: p);
      }
    });
  }

  @override
  void onLaunchArg(String arg) {
    _handleExternalLaunchArg(arg);
  }

  @override
  void onTrayAction(String action) {
    if (action == 'pause_all') {
      DaemonManager.instance.pauseAll();
    } else if (action == 'resume_all') {
      DaemonManager.instance.resumeAll();
    }
  }

  void _handleExternalLaunchArg(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty || trimmed.toLowerCase() == '--minimized') return;
    if (trimmed.toLowerCase().startsWith('magnet:?')) {
      showAddTorrentDialog(context, _controller, prefilledMagnet: trimmed);
    } else if (trimmed.toLowerCase().endsWith('.torrent')) {
      showAddTorrentDialog(
        context,
        _controller,
        prefilledTorrentPath: trimmed,
      );
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.detached) {
      DaemonManager.instance.shutdown();
    }
  }

  bool _isTextInputFocused() {
    final focus = FocusManager.instance.primaryFocus;
    final ctx = focus?.context;
    if (ctx == null) return false;
    return ctx.widget is EditableText ||
        ctx.findAncestorWidgetOfExactType<EditableText>() != null;
  }

  KeyEventResult _handleKeyEvent(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;

    final keys = HardwareKeyboard.instance.logicalKeysPressed;
    final ctrl = keys.contains(LogicalKeyboardKey.controlLeft) ||
        keys.contains(LogicalKeyboardKey.controlRight);
    final editingText = _isTextInputFocused();

    if (ctrl && event.logicalKey == LogicalKeyboardKey.keyF) {
      _searchFocusNode.requestFocus();
      return KeyEventResult.handled;
    }
    if (ctrl && event.logicalKey == LogicalKeyboardKey.keyK) {
      _controller.setScreen(
        _controller.screen == AppScreen.search
            ? AppScreen.list
            : AppScreen.search,
      );
      return KeyEventResult.handled;
    }
    if (ctrl && event.logicalKey == LogicalKeyboardKey.keyO) {
      showAddTorrentDialog(context, _controller);
      return KeyEventResult.handled;
    }
    if (ctrl &&
        event.logicalKey == LogicalKeyboardKey.keyA &&
        !editingText &&
        _controller.screen == AppScreen.list) {
      _controller.selectAllVisible();
      return KeyEventResult.handled;
    }
    if (ctrl && event.logicalKey == LogicalKeyboardKey.keyV && !editingText) {
      Clipboard.getData('text/plain').then((data) {
        final txt = data?.text?.trim() ?? '';
        if (txt.toLowerCase().startsWith('magnet:?') && mounted) {
          showAddTorrentDialog(context, _controller, prefilledMagnet: txt);
        }
      });
      return KeyEventResult.handled;
    }

    if (event.logicalKey == LogicalKeyboardKey.escape && !editingText) {
      if (_controller.selectedIds.isNotEmpty) {
        _controller.clearSelection();
        return KeyEventResult.handled;
      }
      if (_controller.selectedDetailId != null) {
        _controller.openDetails(null);
        return KeyEventResult.handled;
      }
    }

    if (!editingText && _controller.screen == AppScreen.list) {
      if (event.logicalKey == LogicalKeyboardKey.space) {
        _controller.togglePauseResumeSelected();
        return KeyEventResult.handled;
      }
      if (event.logicalKey == LogicalKeyboardKey.delete &&
          _controller.selectedIds.isNotEmpty) {
        final l = _controller.l10n;
        showDeleteTorrentDialog(
          context,
          _controller,
          ids: _controller.selectedIds.toList(),
          titleLabel: l.tr(
            'Usunąć zaznaczone pozycje (${_controller.selectedIds.length})?',
            'Remove selected items (${_controller.selectedIds.length})?',
          ),
        );
        return KeyEventResult.handled;
      }
    }

    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: kBackgroundColor,
      body: Focus(
        focusNode: _rootFocusNode,
        autofocus: true,
        onKeyEvent: _handleKeyEvent,
        child: Stack(
          children: [
            const BackgroundBubbles(),
            AnimatedBuilder(
              animation: _controller,
              builder: (context, _) {
                return Column(
                  children: [
                    CustomWindowBar(
                      sectionLabel: _activeSectionLabel(),
                    ),
                    if (_controller.screen == AppScreen.list)
                      TopToolbar(
                        controller: _controller,
                        searchController: _searchController,
                        searchFocusNode: _searchFocusNode,
                        onAddTorrent: () =>
                            showAddTorrentDialog(context, _controller),
                        onCreateTorrent: () =>
                            showCreateTorrentDialog(context, _controller),
                      ),
                    if (_controller.daemonError != null)
                      Padding(
                        padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 14,
                            vertical: 10,
                          ),
                          decoration: BoxDecoration(
                            color: Colors.redAccent.withValues(alpha: 0.14),
                            borderRadius: BorderRadius.circular(12),
                            border: Border.all(
                              color: Colors.redAccent.withValues(alpha: 0.6),
                            ),
                          ),
                          child: Row(
                            children: [
                              const Icon(Icons.error_outline_rounded,
                                  color: Colors.redAccent, size: 18),
                              const SizedBox(width: 10),
                              Expanded(
                                child: Text(
                                  _controller.daemonError!,
                                  style: const TextStyle(
                                      color: Colors.white, fontSize: 12.5),
                                ),
                              ),
                              TextButton(
                                onPressed: _controller.retryDaemon,
                                child: Text(
                                  _controller.l10n.retry,
                                  style: const TextStyle(
                                    color: Colors.redAccent,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    if (_controller.postCompleteCountdownSeconds != null)
                      _buildCountdownBanner(),
                    Expanded(
                      child: _buildActiveScreen(),
                    ),
                    BottomStatusBar(controller: _controller),
                  ],
                );
              },
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildCountdownBanner() {
    final l = _controller.l10n;
    final secs = _controller.postCompleteCountdownSeconds ?? 0;
    final act = _controller.pendingPowerAction ?? 'none';
    final actLabel = act == 'quit'
        ? l.tr('zamknięcia TurboTorrent', 'closing TurboTorrent')
        : (act == 'sleep'
            ? l.tr('uśpienia komputera', 'sleeping computer')
            : l.tr('wyłączenia komputera', 'shutting down computer'));
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
        decoration: BoxDecoration(
          color: Colors.amberAccent.withValues(alpha: 0.14),
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: Colors.amberAccent.withValues(alpha: 0.65)),
        ),
        child: Row(
          children: [
            const Icon(Icons.timer_outlined,
                color: Colors.amberAccent, size: 18),
            const SizedBox(width: 10),
            Expanded(
              child: Text(
                l.tr(
                  'Wszystkie pobierania ukończone — za $secs s nastąpi $actLabel.',
                  'All downloads completed — $actLabel in ${secs}s.',
                ),
                style: const TextStyle(color: Colors.white, fontSize: 12.5),
              ),
            ),
            TextButton(
              onPressed: _controller.cancelPostCompleteCountdown,
              child: Text(
                l.tr('Anuluj', 'Cancel'),
                style: const TextStyle(
                    color: Colors.amberAccent, fontWeight: FontWeight.w700),
              ),
            ),
          ],
        ),
      ),
    );
  }

  String _activeSectionLabel() {
    final l = _controller.l10n;
    switch (_controller.screen) {
      case AppScreen.list:
        return l.tr('Transfery', 'Transfers');
      case AppScreen.search:
        return l.tr('Szukaj', 'Search');
      case AppScreen.rss:
        return 'RSS';
      case AppScreen.diagnostics:
        return l.tr('Logi', 'Logs');
      case AppScreen.settings:
        return l.tr('Konfiguracja', 'Config');
    }
  }

  Widget _buildActiveScreen() {
    switch (_controller.screen) {
      case AppScreen.list:
        return TorrentListView(
          controller: _controller,
          onAddTorrent: () => showAddTorrentDialog(context, _controller),
        );
      case AppScreen.search:
        return SearchView(controller: _controller);
      case AppScreen.rss:
        return RssView(controller: _controller);
      case AppScreen.diagnostics:
        return DiagnosticsView(controller: _controller);
      case AppScreen.settings:
        return SettingsView(controller: _controller);
    }
  }
}
