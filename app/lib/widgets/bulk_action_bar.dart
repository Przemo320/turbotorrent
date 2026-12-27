import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';

class BulkActionBar extends StatelessWidget {
  final AppController controller;
  final VoidCallback onBulkPause;
  final VoidCallback onBulkResume;
  final VoidCallback onBulkQueueTop;
  final VoidCallback onBulkQueueBottom;
  final VoidCallback onBulkCategory;
  final VoidCallback onBulkDelete;

  const BulkActionBar({
    super.key,
    required this.controller,
    required this.onBulkPause,
    required this.onBulkResume,
    required this.onBulkQueueTop,
    required this.onBulkQueueBottom,
    required this.onBulkCategory,
    required this.onBulkDelete,
  });

  @override
  Widget build(BuildContext context) {
    final count = controller.selectedIds.length;
    if (count < 2) return const SizedBox.shrink();
    final l = controller.l10n;

    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 10),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
        decoration: BoxDecoration(
          color: kSurfaceActive,
          borderRadius: BorderRadius.circular(14),
          border: Border.all(color: kPrimaryColor),
        ),
        child: SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: Row(
            children: [
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                decoration: BoxDecoration(
                  color: kPrimaryColor,
                  borderRadius: BorderRadius.circular(10),
                ),
                child: Text(
                  l.tr('Zaznaczono: $count', 'Selected: $count'),
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              const SizedBox(width: 12),
              _BulkBtn(
                icon: Icons.play_arrow_rounded,
                label: l.tr('Wznów', 'Resume'),
                onTap: onBulkResume,
              ),
              const SizedBox(width: 8),
              _BulkBtn(
                icon: Icons.pause_rounded,
                label: l.tr('Wstrzymaj', 'Pause'),
                onTap: onBulkPause,
              ),
              const SizedBox(width: 8),
              _BulkBtn(
                icon: Icons.vertical_align_top_rounded,
                label: l.tr('Na początek kolejki', 'Queue top'),
                onTap: onBulkQueueTop,
              ),
              const SizedBox(width: 8),
              _BulkBtn(
                icon: Icons.vertical_align_bottom_rounded,
                label: l.tr('Na koniec kolejki', 'Queue bottom'),
                onTap: onBulkQueueBottom,
              ),
              const SizedBox(width: 8),
              _BulkBtn(
                icon: Icons.label_outline_rounded,
                label: l.tr('Kategoria', 'Category'),
                onTap: onBulkCategory,
              ),
              const SizedBox(width: 8),
              _BulkBtn(
                icon: Icons.delete_outline_rounded,
                label: l.tr('Usuń', 'Delete'),
                danger: true,
                onTap: onBulkDelete,
              ),
              const SizedBox(width: 8),
              IconButton(
                tooltip: l.tr('Odznacz wszystko', 'Clear selection'),
                onPressed: controller.clearSelection,
                icon: const Icon(Icons.close_rounded,
                    size: 18, color: kTextSecondary),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _BulkBtn extends StatelessWidget {
  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final bool danger;

  const _BulkBtn({
    required this.icon,
    required this.label,
    required this.onTap,
    this.danger = false,
  });

  @override
  Widget build(BuildContext context) {
    final c = danger ? Colors.redAccent : kTextPrimary;
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(10),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
        decoration: BoxDecoration(
          color: kSurfaceColor,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(
            color: danger ? Colors.redAccent.withValues(alpha: 0.5) : kBorderColor,
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 16, color: c),
            const SizedBox(width: 6),
            Text(
              label,
              style: TextStyle(
                color: c,
                fontSize: 12,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
