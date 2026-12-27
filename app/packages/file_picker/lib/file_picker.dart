import 'package:flutter/services.dart';

enum FileType {
  any,
  media,
  image,
  video,
  audio,
  custom,
}

class PlatformFile {
  final String name;
  final String? path;
  final int size;

  const PlatformFile({
    required this.name,
    required this.path,
    this.size = 0,
  });
}

class FilePickerResult {
  final List<PlatformFile> files;
  const FilePickerResult(this.files);
}

class FilePicker {
  FilePicker._();
  static final FilePicker platform = FilePicker._();

  static const MethodChannel _channel = MethodChannel('turbotorrent/window');

  Future<FilePickerResult?> pickFiles({
    FileType type = FileType.any,
    List<String>? allowedExtensions,
  }) async {
    final path = await _channel.invokeMethod<String>('pickFile', {
      'extensions': allowedExtensions ?? const <String>[],
    });
    if (path == null || path.trim().isEmpty) {
      return null;
    }
    final normalized = path.trim();
    final parts = normalized.split(RegExp(r'[\\/]'));
    final fileName = parts.isNotEmpty ? parts.last : normalized;
    return FilePickerResult([
      PlatformFile(name: fileName, path: normalized),
    ]);
  }

  Future<String?> getDirectoryPath() async {
    final dir = await _channel.invokeMethod<String>('pickDirectory');
    if (dir == null || dir.trim().isEmpty) {
      return null;
    }
    return dir.trim();
  }

  Future<String?> saveFile({
    String? fileName,
    String? dialogTitle,
    List<String>? allowedExtensions,
  }) async {
    final ext = (allowedExtensions != null && allowedExtensions.isNotEmpty)
        ? allowedExtensions.first.replaceAll('.', '').toLowerCase()
        : 'torrent';
    final path = await _channel.invokeMethod<String>('saveFile', {
      'fileName': fileName ?? 'nowy.$ext',
      'dialogTitle': dialogTitle ?? '',
      'ext': ext,
    });
    if (path == null || path.trim().isEmpty) {
      return null;
    }
    return path.trim();
  }
}
