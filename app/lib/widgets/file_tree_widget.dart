import 'package:flutter/material.dart';

import '../l10n/app_localizations.dart';
import '../models.dart';
import '../theme.dart';

class _FolderNode {
  final String name;
  final String fullPath;
  final Map<String, _FolderNode> children = {};
  final List<FileDetail> files = [];

  _FolderNode(this.name, this.fullPath);

  List<int> allFileIndices() {
    final res = <int>[];
    for (final f in files) {
      res.add(f.index);
    }
    for (final c in children.values) {
      res.addAll(c.allFileIndices());
    }
    return res;
  }

  int totalBytes() {
    var sum = 0;
    for (final f in files) {
      sum += f.length;
    }
    for (final c in children.values) {
      sum += c.totalBytes();
    }
    return sum;
  }

  int downloadedBytes() {
    var sum = 0;
    for (final f in files) {
      sum += f.downloadedBytes;
    }
    for (final c in children.values) {
      sum += c.downloadedBytes();
    }
    return sum;
  }
}

class FileTreeWidget extends StatefulWidget {
  final List<FileDetail> files;
  final AppLocalizations l10n;
  final void Function(List<int> updatedPriorities) onPrioritiesChanged;

  const FileTreeWidget({
    super.key,
    required this.files,
    required this.l10n,
    required this.onPrioritiesChanged,
  });

  @override
  State<FileTreeWidget> createState() => _FileTreeWidgetState();
}

class _FileTreeWidgetState extends State<FileTreeWidget> {
  final Set<String> _collapsed = {};

  _FolderNode _buildTree() {
    final root = _FolderNode('', '');
    for (final f in widget.files) {
      final norm = f.path.replaceAll('\\', '/');
      final parts = norm.split('/').where((s) => s.isNotEmpty).toList();
      if (parts.length <= 1) {
        root.files.add(f);
        continue;
      }
      var cur = root;
      for (var i = 0; i < parts.length - 1; i++) {
        final seg = parts[i];
        final nextPath = cur.fullPath.isEmpty ? seg : '${cur.fullPath}/$seg';
        cur = cur.children.putIfAbsent(seg, () => _FolderNode(seg, nextPath));
      }
      cur.files.add(f);
    }
    return root;
  }

  void _setPriorityForIndices(List<int> indices, int priority) {
    final maxIdx = widget.files.isEmpty
        ? -1
        : widget.files.map((f) => f.index).reduce((a, b) => a > b ? a : b);
    if (maxIdx < 0) return;
    final list = List<int>.filled(maxIdx + 1, 1);
    for (final f in widget.files) {
      list[f.index] = f.priority;
    }
    for (final idx in indices) {
      if (idx >= 0 && idx < list.length) {
        list[idx] = priority;
      }
    }
    widget.onPrioritiesChanged(list);
  }

  @override
  Widget build(BuildContext context) {
    if (widget.files.isEmpty) {
      return Center(
        child: Text(
          widget.l10n.tr('Brak listy plików (pobieranie metadanych)...',
              'Waiting for file list (fetching metadata)...'),
          style: const TextStyle(color: kTextSecondary),
        ),
      );
    }
    final root = _buildTree();
    final rows = <Widget>[];
    _collectRows(root, 0, rows);

    return ListView.separated(
      itemCount: rows.length,
      separatorBuilder: (_, _) => const SizedBox(height: 6),
      itemBuilder: (_, idx) => rows[idx],
    );
  }

  void _collectRows(_FolderNode node, int depth, List<Widget> out) {
    final folderNames = node.children.keys.toList()..sort();
    for (final name in folderNames) {
      final child = node.children[name]!;
      final collapsed = _collapsed.contains(child.fullPath);
      final total = child.totalBytes();
      final done = child.downloadedBytes();
      final pct = total > 0 ? (done / total).clamp(0.0, 1.0) : 0.0;
      final indices = child.allFileIndices();

      out.add(
        Container(
          margin: EdgeInsets.only(left: depth * 16.0),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          decoration: BoxDecoration(
            color: kSurfaceColor,
            borderRadius: BorderRadius.circular(12),
            border: Border.all(color: kBorderColor),
          ),
          child: Row(
            children: [
              InkWell(
                onTap: () {
                  setState(() {
                    if (collapsed) {
                      _collapsed.remove(child.fullPath);
                    } else {
                      _collapsed.add(child.fullPath);
                    }
                  });
                },
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      collapsed
                          ? Icons.keyboard_arrow_right_rounded
                          : Icons.keyboard_arrow_down_rounded,
                      size: 18,
                      color: kAccentGlow,
                    ),
                    const SizedBox(width: 4),
                    const Icon(Icons.folder_rounded,
                        size: 17, color: kAccentGlow),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: kTextPrimary,
                        fontSize: 13,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      '${formatBytes(done)} / ${formatBytes(total)} (${(pct * 100).toStringAsFixed(0)}%)',
                      style: const TextStyle(
                        color: kTextSecondary,
                        fontSize: 11,
                      ),
                    ),
                  ],
                ),
              ),
              _PriorityMenuButton(
                l10n: widget.l10n,
                currentPriority: null,
                onSelected: (p) => _setPriorityForIndices(indices, p),
              ),
            ],
          ),
        ),
      );

      if (!collapsed) {
        _collectRows(child, depth + 1, out);
      }
    }

    final sortedFiles = [...node.files]
      ..sort((a, b) => a.path.compareTo(b.path));
    for (final f in sortedFiles) {
      final norm = f.path.replaceAll('\\', '/');
      final fileName = norm.split('/').last;
      final skipped = f.priority == 0;
      out.add(
        Container(
          margin: EdgeInsets.only(left: depth * 16.0),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          decoration: BoxDecoration(
            color: kBackgroundColor.withValues(alpha: 0.7),
            borderRadius: BorderRadius.circular(12),
            border: Border.all(
              color: f.priority == 7 ? kPrimaryColor : kBorderColor,
            ),
          ),
          child: Row(
            children: [
              Icon(
                skipped
                    ? Icons.visibility_off_outlined
                    : Icons.insert_drive_file_outlined,
                size: 16,
                color: skipped
                    ? kTextSecondary
                    : (f.priority == 7 ? kAccentGlow : kTextPrimary),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      fileName,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: skipped ? kTextSecondary : kTextPrimary,
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                        decoration:
                            skipped ? TextDecoration.lineThrough : null,
                      ),
                    ),
                    const SizedBox(height: 4),
                    Row(
                      children: [
                        Expanded(
                          child: ClipRRect(
                            borderRadius: BorderRadius.circular(4),
                            child: LinearProgressIndicator(
                              value: f.progress.clamp(0.0, 1.0),
                              minHeight: 4,
                              backgroundColor: kSurfaceColor,
                              valueColor: AlwaysStoppedAnimation<Color>(
                                skipped ? kBorderColor : kAccentGlow,
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          '${formatBytes(f.length)} • ${(f.progress * 100).toStringAsFixed(0)}%',
                          style: const TextStyle(
                            color: kTextSecondary,
                            fontSize: 11,
                          ),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              _PriorityMenuButton(
                l10n: widget.l10n,
                currentPriority: f.priority,
                onSelected: (p) => _setPriorityForIndices([f.index], p),
              ),
            ],
          ),
        ),
      );
    }
  }
}

class _PriorityMenuButton extends StatelessWidget {
  final AppLocalizations l10n;
  final int? currentPriority;
  final ValueChanged<int> onSelected;

  const _PriorityMenuButton({
    required this.l10n,
    required this.currentPriority,
    required this.onSelected,
  });

  String _label() {
    switch (currentPriority) {
      case 0:
        return l10n.prioritySkip;
      case 7:
        return l10n.priorityHigh;
      case 1:
        return l10n.priorityNormal;
      default:
        return l10n.tr('Priorytet', 'Priority');
    }
  }

  Color _color() {
    switch (currentPriority) {
      case 0:
        return kTextSecondary;
      case 7:
        return Colors.greenAccent;
      default:
        return kAccentGlow;
    }
  }

  @override
  Widget build(BuildContext context) {
    return PopupMenuButton<int>(
      color: kSurfaceColor,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: const BorderSide(color: kBorderColor),
      ),
      onSelected: onSelected,
      itemBuilder: (_) => [
        PopupMenuItem(value: 0, child: Text(l10n.prioritySkip)),
        PopupMenuItem(value: 1, child: Text(l10n.priorityNormal)),
        PopupMenuItem(value: 7, child: Text(l10n.priorityHigh)),
      ],
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
        decoration: BoxDecoration(
          color: kSurfaceColor,
          borderRadius: BorderRadius.circular(10),
          border: Border.all(color: kBorderColor),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              _label(),
              style: TextStyle(
                color: _color(),
                fontSize: 11.5,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(width: 4),
            const Icon(Icons.arrow_drop_down_rounded,
                size: 16, color: kTextSecondary),
          ],
        ),
      ),
    );
  }
}
