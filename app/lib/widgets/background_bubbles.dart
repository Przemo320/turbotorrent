import 'package:flutter/material.dart';

import '../theme.dart';

class BackgroundBubbles extends StatelessWidget {
  const BackgroundBubbles({super.key});

  @override
  Widget build(BuildContext context) {
    final cw = MediaQuery.of(context).size.width;
    final size = (cw * 0.30).clamp(260.0, 460.0);
    final row1Bottom = -size * 0.77;
    final row2Bottom = -size * 0.83;

    return Positioned(
      bottom: 0,
      left: 0,
      right: 0,
      height: size * 0.35,
      child: IgnorePointer(
        child: Stack(
          clipBehavior: Clip.hardEdge,
          children: [
            _buildBubble(row1Bottom, cw * 0.02 - size * 0.35, size),
            _buildBubble(row1Bottom, cw * 0.24 - size * 0.50, size),
            _buildBubble(row1Bottom, cw * 0.50 - size * 0.50, size),
            _buildBubble(row1Bottom, cw * 0.76 - size * 0.50, size),
            _buildBubble(row1Bottom, cw * 0.98 - size * 0.65, size),
            _buildBubble(row2Bottom, cw * 0.14 - size * 0.50, size),
            _buildBubble(row2Bottom, cw * 0.37 - size * 0.50, size),
            _buildBubble(row2Bottom, cw * 0.63 - size * 0.50, size),
            _buildBubble(row2Bottom, cw * 0.86 - size * 0.50, size),
          ],
        ),
      ),
    );
  }

  Widget _buildBubble(double bottom, double left, double size) {
    return Positioned(
      bottom: bottom,
      left: left,
      child: Container(
        width: size,
        height: size,
        decoration: const BoxDecoration(
          color: kBubbleColor,
          shape: BoxShape.circle,
        ),
      ),
    );
  }
}
