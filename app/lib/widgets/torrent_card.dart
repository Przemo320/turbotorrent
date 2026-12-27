import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../l10n/app_localizations.dart';
import '../models.dart';
import '../theme.dart';
import 'common_widgets.dart';

class TorrentCard extends StatefulWidget {
  final TorrentSummary torrent;
  final List<CategoryConfig> categories;
  final AppLocalizations l10n;
  final bool isSelected;
  final bool isDetailOpen;
  final bool isFavorite;
  final VoidCallback onTapCard;
  final VoidCallback onTogglePause;
  final VoidCallback onToggleFavorite;
  final VoidCallback onDelete;
  final VoidCallback onForceRecheck;
  final VoidCallback onMoveStorage;
  final VoidCallback onOpenFolder;
  final VoidCallback onEditCategoryTags;
  final void Function(String action) onQueueAction;

  const TorrentCard({
    super.key,
    required this.torrent,
    required this.categories,
    required this.l10n,
    required this.isSelected,
    required this.isDetailOpen,
    required this.isFavorite,
    required this.onTapCard,
    required this.onTogglePause,
    required this.onToggleFavorite,
    required this.onDelete,
    required this.onForceRecheck,
    required this.onMoveStorage,
    required this.onOpenFolder,
    required this.onEditCategoryTags,
    required this.onQueueAction,
  });

  @override
  State<TorrentCard> createState() => _TorrentCardState();
}

class _TorrentCardState extends State<TorrentCard> {
  bool _hovered = false;

  Color _categoryColor() {
    for (final c in widget.categories) {
      if (c.name == widget.torrent.category) {
        return colorFromHex(c.colorHex);
      }
    }
    return kPrimaryColor;
  }

  @override
  Widget build(BuildContext context) {
    final t = widget.torrent;
    final l = widget.l10n;
    final stColor = statusColorForState(t.state);
    final pct = (t.progress * 100).clamp(0.0, 100.0);
    final borderColor = widget.isSelected || widget.isDetailOpen
        ? kPrimaryColor
        : (_hovered ? kAccentGlow.withValues(alpha: 0.65) : kBorderColor);
    final bgColor =
        widget.isSelected || widget.isDetailOpen ? kSurfaceActive : kSurfaceColor;

    return MouseRegion(
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTapCard,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
            color: bgColor,
            borderRadius: BorderRadius.circular(16),
            border: Border.all(
              color: borderColor,
              width: widget.isSelected ? 1.5 : 1.0,
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Container(
                    width: 34,
                    height: 34,
                    decoration: BoxDecoration(
                      color: stColor.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(10),
                    ),
                    child: Icon(statusIconForState(t.state),
                        size: 18, color: stColor),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          t.name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: kTextPrimary,
                            fontSize: 14,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const SizedBox(height: 3),
                        Wrap(
                          spacing: 8,
                          runSpacing: 4,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            Text(
                              l.statusLabel(t.state),
                              style: TextStyle(
                                color: stColor,
                                fontSize: 11.5,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                            if (t.queuePosition > 0)
                              Text(
                                '#${t.queuePosition}',
                                style: const TextStyle(
                                  color: kTextSecondary,
                                  fontSize: 11.5,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                            Text(
                              '${formatBytes(t.downloadedBytes)} / ${formatBytes(t.totalBytes)}',
                              style: const TextStyle(
                                color: kTextSecondary,
                                fontSize: 11.5,
                              ),
                            ),
                            if (t.category.isNotEmpty)
                              NavyTagChip(
                                label: t.category,
                                color: _categoryColor(),
                              ),
                            for (final tag in t.tags)
                              NavyTagChip(
                                label: '#$tag',
                                color: kAccentGlow,
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  IconButton(
                    tooltip: l.tr('Ulubiony', 'Favorite'),
                    onPressed: widget.onToggleFavorite,
                    icon: Icon(
                      widget.isFavorite
                          ? Icons.star_rounded
                          : Icons.star_border_rounded,
                      size: 19,
                      color: widget.isFavorite
                          ? Colors.amberAccent
                          : kTextSecondary,
                    ),
                  ),
                  IconButton(
                    tooltip: t.isPaused || t.isError
                        ? l.tr('Wznów', 'Resume')
                        : l.tr('Wstrzymaj', 'Pause'),
                    onPressed: widget.onTogglePause,
                    icon: Icon(
                      t.isPaused || t.isError
                          ? Icons.play_arrow_rounded
                          : Icons.pause_rounded,
                      size: 20,
                      color: kTextPrimary,
                    ),
                  ),
                  IconButton(
                    tooltip: l.openFolderExplorer,
                    onPressed: widget.onOpenFolder,
                    icon: const Icon(
                      Icons.folder_open_rounded,
                      size: 18,
                      color: kAccentGlow,
                    ),
                  ),
                  PopupMenuButton<String>(
                    color: kSurfaceColor,
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(14),
                      side: const BorderSide(color: kBorderColor),
                    ),
                    icon: const Icon(Icons.more_vert_rounded,
                        size: 19, color: kTextSecondary),
                    onSelected: (val) {
                      switch (val) {
                        case 'open_folder':
                          widget.onOpenFolder();
                          break;
                        case 'recheck':
                          widget.onForceRecheck();
                          break;
                        case 'move':
                          widget.onMoveStorage();
                          break;
                        case 'cat':
                          widget.onEditCategoryTags();
                          break;
                        case 'next':
                        case 'up':
                        case 'down':
                        case 'top':
                        case 'bottom':
                          widget.onQueueAction(val);
                          break;
                        case 'delete':
                          widget.onDelete();
                          break;
                      }
                    },
                    itemBuilder: (_) => [
                      PopupMenuItem(
                        value: 'open_folder',
                        child: Text(l.openFolderExplorer),
                      ),
                      PopupMenuItem(
                        value: 'next',
                        child: Text(
                            l.tr('Pobierz jako następne', 'Download next')),
                      ),
                      PopupMenuItem(
                        value: 'up',
                        child: Text(l.tr('Przesuń w górę', 'Move up')),
                      ),
                      PopupMenuItem(
                        value: 'down',
                        child: Text(l.tr('Przesuń w dół', 'Move down')),
                      ),
                      const PopupMenuDivider(),
                      PopupMenuItem(
                        value: 'recheck',
                        child: Text(l.forceRecheck),
                      ),
                      PopupMenuItem(
                        value: 'move',
                        child: Text(l.moveStorage),
                      ),
                      PopupMenuItem(
                        value: 'cat',
                        child: Text(l.tr('Kategoria i tagi', 'Category & tags')),
                      ),
                      const PopupMenuDivider(),
                      PopupMenuItem(
                        value: 'delete',
                        child: Text(
                          l.tr('Usuń', 'Delete'),
                          style: const TextStyle(color: Colors.redAccent),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
              const SizedBox(height: 10),
              ClipRRect(
                borderRadius: BorderRadius.circular(6),
                child: LinearProgressIndicator(
                  value: t.progress.clamp(0.0, 1.0),
                  minHeight: 6,
                  backgroundColor: kBackgroundColor,
                  valueColor: AlwaysStoppedAnimation<Color>(stColor),
                ),
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 14,
                runSpacing: 4,
                alignment: WrapAlignment.spaceBetween,
                children: [
                  Text(
                    '${pct.toStringAsFixed(1)}%',
                    style: const TextStyle(
                      color: kAccentGlow,
                      fontSize: 12,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  Text(
                    '↓ ${formatSpeed(t.downloadBps)}  •  ↑ ${formatSpeed(t.uploadBps)}',
                    style: const TextStyle(
                      color: kTextPrimary,
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  Text(
                    '${l.tr('Seedy', 'Seeds')}: ${t.seedsConnected}/${t.seedsKnown}  •  ${l.tr('Peerzy', 'Peers')}: ${t.peersConnected}/${t.leechersKnown}',
                    style: const TextStyle(
                      color: kTextSecondary,
                      fontSize: 11.5,
                    ),
                  ),
                  Text(
                    'ETA: ${formatEta(t.etaSeconds)}  •  Ratio: ${t.ratio.toStringAsFixed(2)}',
                    style: const TextStyle(
                      color: kTextSecondary,
                      fontSize: 11.5,
                    ),
                  ),
                ],
              ),
              if (t.isError &&
                  t.errorMessage != null &&
                  t.errorMessage!.trim().isNotEmpty) ...[
                const SizedBox(height: 10),
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                  decoration: BoxDecoration(
                    color: Colors.redAccent.withValues(alpha: 0.12),
                    borderRadius: BorderRadius.circular(12),
                    border: Border.all(
                      color: Colors.redAccent.withValues(alpha: 0.55),
                    ),
                  ),
                  child: Row(
                    children: [
                      const Icon(Icons.warning_amber_rounded,
                          size: 18, color: Colors.redAccent),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          t.errorMessage!,
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: 12,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      ElevatedButton(
                        style: ElevatedButton.styleFrom(
                          backgroundColor: Colors.redAccent,
                          foregroundColor: Colors.white,
                          padding: const EdgeInsets.symmetric(
                              horizontal: 12, vertical: 6),
                          minimumSize: Size.zero,
                          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                          shape: RoundedRectangleBorder(
                            borderRadius: BorderRadius.circular(10),
                          ),
                        ),
                        onPressed: widget.onTogglePause,
                        child: Text(
                          l.retry,
                          style: const TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

bool isCtrlPressed() {
  final keys = HardwareKeyboard.instance.logicalKeysPressed;
  return keys.contains(LogicalKeyboardKey.controlLeft) ||
      keys.contains(LogicalKeyboardKey.controlRight);
}

bool isShiftPressed() {
  final keys = HardwareKeyboard.instance.logicalKeysPressed;
  return keys.contains(LogicalKeyboardKey.shiftLeft) ||
      keys.contains(LogicalKeyboardKey.shiftRight);
}
