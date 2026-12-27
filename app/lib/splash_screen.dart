import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'daemon_manager.dart';
import 'main.dart';
import 'theme.dart';
import 'window_bar.dart';

class SplashCurtain extends StatefulWidget {
  final bool autoStartDaemon;

  const SplashCurtain({
    super.key,
    this.autoStartDaemon = true,
  });

  @override
  State<SplashCurtain> createState() => _SplashCurtainState();
}

class _SplashCurtainState extends State<SplashCurtain>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller;
  late final Animation<double> _slideAnimation;

  String? _startupError;
  bool _daemonReady = false;
  bool _curtainOpenDone = false;

  @override
  void initState() {
    super.initState();
    _daemonReady = !widget.autoStartDaemon;

    _controller = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 1050),
    );

    _slideAnimation = CurvedAnimation(
      parent: _controller,
      curve: Curves.easeInOutCubic,
    );

    _bootAndOpenCurtain();
  }

  Future<void> _bootAndOpenCurtain() async {
    setState(() => _startupError = null);

    if (widget.autoStartDaemon) {
      try {
        await DaemonManager.instance.ensureStarted();
        if (mounted) {
          setState(() => _daemonReady = true);
        }
      } catch (e) {
        if (mounted) {
          setState(() => _startupError = e.toString());
        }
        return;
      }
    }

    if (!mounted) return;
    // Allow MainAppScreen to finish initial layout and shader warm-up
    // behind the opaque curtain before starting the slide transition.
    await WidgetsBinding.instance.endOfFrame;
    if (!mounted) return;
    await Future<void>.delayed(const Duration(milliseconds: 140));
    if (!mounted) return;
    await _controller.forward();
    if (mounted) {
      setState(() => _curtainOpenDone = true);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.of(context).size;
    final screenHeight = size.height;
    final screenWidth = size.width;
    // Exact circumcircle diameter covering all viewport corners (with small AA margin).
    final circleSize =
        math.sqrt(screenWidth * screenWidth + screenHeight * screenHeight) + 8.0;
    final slideFraction = ((circleSize + screenWidth) / 2.0 + 4.0) / circleSize;

    final circleLayer = RepaintBoundary(
      child: SizedBox(
        width: circleSize,
        height: circleSize,
        child: const DecoratedBox(
          decoration: BoxDecoration(
            color: Color(0xFF1B3B75),
            shape: BoxShape.circle,
          ),
        ),
      ),
    );

    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: const SystemUiOverlayStyle(
        statusBarColor: Colors.transparent,
        statusBarIconBrightness: Brightness.light,
        systemNavigationBarColor: kSurfaceColor,
        systemNavigationBarIconBrightness: Brightness.light,
      ),
      child: Scaffold(
        backgroundColor: kBackgroundColor,
        body: Stack(
          alignment: Alignment.center,
          children: [
            if (!_daemonReady) const BackgroundBubbles(),
            if (_daemonReady)
              IgnorePointer(
                ignoring: !_curtainOpenDone,
                child: MainAppScreen(
                  enableDaemon: widget.autoStartDaemon,
                ),
              ),
            if (!_curtainOpenDone)
              IgnorePointer(
                ignoring: _startupError == null,
                child: Stack(
                  alignment: Alignment.center,
                  children: [
                    Positioned(
                      left: (screenWidth - circleSize) / 2,
                      top: (screenHeight - circleSize) / 2,
                      child: SlideTransition(
                        position: Tween<Offset>(
                          begin: Offset.zero,
                          end: Offset(-slideFraction, 0),
                        ).animate(_slideAnimation),
                        child: circleLayer,
                      ),
                    ),
                    Positioned(
                      right: (screenWidth - circleSize) / 2,
                      top: (screenHeight - circleSize) / 2,
                      child: SlideTransition(
                        position: Tween<Offset>(
                          begin: Offset.zero,
                          end: Offset(slideFraction, 0),
                        ).animate(_slideAnimation),
                        child: circleLayer,
                      ),
                    ),
                    if (_startupError != null) ...[
                      Container(
                        constraints: const BoxConstraints(maxWidth: 460),
                        padding: const EdgeInsets.all(24),
                        decoration: BoxDecoration(
                          color: kSurfaceColor,
                          borderRadius: BorderRadius.circular(16),
                          border: Border.all(color: Colors.redAccent),
                        ),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(
                              Icons.error_outline,
                              color: Colors.redAccent,
                              size: 40,
                            ),
                            const SizedBox(height: 12),
                            const Text(
                              'Nie udało się uruchomić usługi pobierania',
                              textAlign: TextAlign.center,
                              style: TextStyle(
                                color: kTextPrimary,
                                fontSize: 17,
                                fontWeight: FontWeight.bold,
                              ),
                            ),
                            const SizedBox(height: 8),
                            Text(
                              _startupError!,
                              textAlign: TextAlign.center,
                              style: const TextStyle(
                                color: kTextSecondary,
                                fontSize: 13,
                              ),
                            ),
                            const SizedBox(height: 18),
                            ElevatedButton(
                              style: ElevatedButton.styleFrom(
                                backgroundColor: kPrimaryColor,
                                foregroundColor: Colors.white,
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 20,
                                  vertical: 12,
                                ),
                                shape: RoundedRectangleBorder(
                                  borderRadius: BorderRadius.circular(12),
                                ),
                              ),
                              onPressed: _bootAndOpenCurtain,
                              child: const Text('Spróbuj ponownie'),
                            ),
                          ],
                        ),
                      ),
                      const Positioned(
                        top: 0,
                        left: 0,
                        right: 0,
                        child: CustomWindowBar(),
                      ),
                    ],
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}
