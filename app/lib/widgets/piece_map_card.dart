import 'package:flutter/material.dart';

import '../l10n/app_localizations.dart';
import '../models.dart';
import '../theme.dart';

class PieceMapCard extends StatelessWidget {
  final TorrentDetails details;
  final AppLocalizations l10n;

  const PieceMapCard({
    super.key,
    required this.details,
    required this.l10n,
  });

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: kSurfaceColor,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: kBorderColor),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: 12,
            runSpacing: 6,
            alignment: WrapAlignment.spaceBetween,
            children: [
              Text(
                '${l10n.tr('Postęp części', 'Piece progress')} (${details.piecesCompleted} / ${details.pieceCount})',
                style: const TextStyle(
                  color: kTextSecondary,
                  fontSize: 12.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  _legendDot(kPrimaryColor, l10n.tr('Pobrane', 'Done')),
                  const SizedBox(width: 12),
                  _legendDot(kAccentGlow, l10n.tr('W trakcie', 'Active')),
                  const SizedBox(width: 12),
                  _legendDot(
                    kBackgroundColor,
                    l10n.tr('Oczekujące', 'Pending'),
                    borderColor: kBorderColor,
                  ),
                ],
              ),
            ],
          ),
          const SizedBox(height: 10),
          ClipRRect(
            borderRadius: BorderRadius.circular(6),
            child: SizedBox(
              height: 12,
              child: Row(
                children: details.pieceStates.map((code) {
                  Color c;
                  switch (code) {
                    case 2:
                      c = kPrimaryColor;
                      break;
                    case 1:
                      c = kAccentGlow;
                      break;
                    case 3:
                      c = kBorderColor.withValues(alpha: 0.35);
                      break;
                    default:
                      c = kBackgroundColor;
                      break;
                  }
                  return Expanded(
                    child: Container(
                      margin: const EdgeInsets.symmetric(horizontal: 0.4),
                      color: c,
                    ),
                  );
                }).toList(),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _legendDot(Color color, String label, {Color? borderColor}) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 9,
          height: 9,
          decoration: BoxDecoration(
            color: color,
            shape: BoxShape.circle,
            border: borderColor != null ? Border.all(color: borderColor) : null,
          ),
        ),
        const SizedBox(width: 5),
        Text(
          label,
          style: const TextStyle(color: kTextSecondary, fontSize: 11.5),
        ),
      ],
    );
  }
}
