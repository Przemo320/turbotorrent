import 'dart:io';

import 'package:flutter/material.dart';
import 'package:window_manager/window_manager.dart';

import 'l10n/app_localizations.dart';
import 'theme.dart';

class CustomWindowBar extends StatefulWidget {
  final String? sectionLabel;
  final String badgeLabel;

  const CustomWindowBar({
    super.key,
    this.sectionLabel,
    this.badgeLabel = 'v1.0.0',
  });

  @override
  State<CustomWindowBar> createState() => _CustomWindowBarState();
}

class _CustomWindowBarState extends State<CustomWindowBar> with WindowListener {
  bool _isMaximized = false;

  @override
  void initState() {
    super.initState();
    if (Platform.isWindows) {
      windowManager.addListener(this);
      _syncMaximizedState();
    }
  }

  Future<void> _syncMaximizedState() async {
    final max = await windowManager.isMaximized();
    if (mounted && max != _isMaximized) {
      setState(() => _isMaximized = max);
    }
  }

  @override
  void dispose() {
    if (Platform.isWindows) {
      windowManager.removeListener(this);
    }
    super.dispose();
  }

  @override
  void onWindowMaximizeChanged(bool isMaximized) {
    if (mounted && isMaximized != _isMaximized) {
      setState(() => _isMaximized = isMaximized);
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!Platform.isWindows) {
      return const SizedBox.shrink();
    }
    final l = AppLocalizations.of(context);

    return Container(
      height: 46,
      color: kBackgroundColor,
      child: Stack(
        children: [
          Row(
            children: [
              Expanded(
                child: GestureDetector(
                  behavior: HitTestBehavior.translucent,
                  onPanStart: (_) => windowManager.startDragging(),
                  onDoubleTap: () async {
                    final next = await windowManager.toggleMaximize();
                    if (mounted) {
                      setState(() => _isMaximized = next);
                    }
                  },
                  onSecondaryTap: () => windowManager.showSystemMenu(),
                  child: Align(
                    alignment: Alignment.centerLeft,
                    child: Padding(
                      padding: const EdgeInsets.only(left: 18, right: 12),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          ClipRRect(
                            borderRadius: BorderRadius.circular(8),
                            child: Image.asset(
                              'assets/turbotorrent_icon.png',
                              width: 28,
                              height: 28,
                              fit: BoxFit.cover,
                              filterQuality: FilterQuality.medium,
                            ),
                          ),
                          const SizedBox(width: 9),
                          const Text(
                            'TurboTorrent',
                            style: TextStyle(
                              color: kTextPrimary,
                              fontSize: 18,
                              fontWeight: FontWeight.w800,
                              letterSpacing: -0.3,
                            ),
                          ),
                          const SizedBox(width: 12),
                          Container(
                            width: 1,
                            height: 20,
                            color: kBorderColor,
                          ),
                          if (widget.sectionLabel != null &&
                              widget.sectionLabel!.isNotEmpty) ...[
                            const SizedBox(width: 12),
                            Flexible(
                              child: Text(
                                widget.sectionLabel!,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: kTextPrimary,
                                  fontSize: 13,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                            ),
                          ],
                          const SizedBox(width: 9),
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 9,
                              vertical: 3,
                            ),
                            decoration: BoxDecoration(
                              color: kSurfaceActive,
                              borderRadius: BorderRadius.circular(9),
                              border: Border.all(color: kBorderColor),
                            ),
                            child: Text(
                              widget.badgeLabel,
                              style: const TextStyle(
                                color: kTextSecondary,
                                fontSize: 11.5,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.only(right: 16),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _WindowControlButton(
                      kind: _WindowControlKind.minimize,
                      tooltip: l.tr('Minimalizuj', 'Minimize'),
                      onTap: () => windowManager.minimize(),
                    ),
                    const SizedBox(width: 6),
                    _WindowControlButton(
                      kind: _isMaximized
                          ? _WindowControlKind.restore
                          : _WindowControlKind.maximize,
                      tooltip: _isMaximized
                          ? l.tr('Przywróć w dół', 'Restore down')
                          : l.tr('Maksymalizuj', 'Maximize'),
                      onTap: () async {
                        final next = await windowManager.toggleMaximize();
                        if (mounted) {
                          setState(() => _isMaximized = next);
                        }
                      },
                    ),
                    const SizedBox(width: 6),
                    _WindowControlButton(
                      kind: _WindowControlKind.close,
                      tooltip: l.tr('Zamknij', 'Close'),
                      onTap: () => windowManager.close(),
                    ),
                  ],
                ),
              ),
            ],
          ),
          if (!_isMaximized)
            Positioned(
              top: 0,
              left: 0,
              right: 140,
              height: 4,
              child: MouseRegion(
                cursor: SystemMouseCursors.resizeUpDown,
                child: GestureDetector(
                  behavior: HitTestBehavior.translucent,
                  onPanStart: (_) => windowManager.startResizingTop(),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

enum _WindowControlKind {
  minimize,
  maximize,
  restore,
  close,
}

class _WindowControlButton extends StatefulWidget {
  final _WindowControlKind kind;
  final String tooltip;
  final VoidCallback onTap;

  const _WindowControlButton({
    required this.kind,
    required this.tooltip,
    required this.onTap,
  });

  @override
  State<_WindowControlButton> createState() => _WindowControlButtonState();
}

class _WindowControlButtonState extends State<_WindowControlButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final isClose = widget.kind == _WindowControlKind.close;
    final bgColor = _hovered
        ? (isClose ? const Color(0xFFD93848) : kSurfaceActive)
        : kSurfaceColor;
    final borderColor = _hovered
        ? (isClose ? Colors.redAccent : kPrimaryColor)
        : kBorderColor;
    final iconColor = _hovered ? Colors.white : kTextSecondary;

    return Tooltip(
      message: widget.tooltip,
      waitDuration: const Duration(milliseconds: 500),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 140),
            width: 34,
            height: 28,
            decoration: BoxDecoration(
              color: bgColor,
              borderRadius: BorderRadius.circular(9),
              border: Border.all(
                color: borderColor,
                width: _hovered ? 1.2 : 1.0,
              ),
            ),
            child: Center(
              child: CustomPaint(
                size: const Size(12, 12),
                painter: _WindowGlyphPainter(
                  kind: widget.kind,
                  color: iconColor,
                  fillColor: bgColor,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _WindowGlyphPainter extends CustomPainter {
  final _WindowControlKind kind;
  final Color color;
  final Color fillColor;

  const _WindowGlyphPainter({
    required this.kind,
    required this.color,
    required this.fillColor,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.6
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;

    final cx = size.width / 2;
    final cy = size.height / 2;

    switch (kind) {
      case _WindowControlKind.minimize:
        canvas.drawLine(
          Offset(cx - 5.0, cy),
          Offset(cx + 5.0, cy),
          stroke,
        );
        break;
      case _WindowControlKind.maximize:
        final rect = Rect.fromCenter(
          center: Offset(cx, cy),
          width: 9.5,
          height: 9.5,
        );
        canvas.drawRRect(
          RRect.fromRectAndRadius(rect, const Radius.circular(2.0)),
          stroke,
        );
        break;
      case _WindowControlKind.restore:
        final backRect = Rect.fromCenter(
          center: Offset(cx + 1.3, cy - 1.3),
          width: 7.5,
          height: 7.5,
        );
        final frontRect = Rect.fromCenter(
          center: Offset(cx - 1.2, cy + 1.2),
          width: 7.5,
          height: 7.5,
        );
        canvas.drawRRect(
          RRect.fromRectAndRadius(backRect, const Radius.circular(1.8)),
          stroke,
        );
        final frontRRect =
            RRect.fromRectAndRadius(frontRect, const Radius.circular(1.8));
        canvas.drawRRect(
          frontRRect,
          Paint()
            ..color = fillColor
            ..style = PaintingStyle.fill,
        );
        canvas.drawRRect(frontRRect, stroke);
        break;
      case _WindowControlKind.close:
        const half = 4.5;
        canvas.drawLine(
          Offset(cx - half, cy - half),
          Offset(cx + half, cy + half),
          stroke,
        );
        canvas.drawLine(
          Offset(cx + half, cy - half),
          Offset(cx - half, cy + half),
          stroke,
        );
        break;
    }
  }

  @override
  bool shouldRepaint(covariant _WindowGlyphPainter oldDelegate) {
    return oldDelegate.kind != kind ||
        oldDelegate.color != color ||
        oldDelegate.fillColor != fillColor;
  }
}
