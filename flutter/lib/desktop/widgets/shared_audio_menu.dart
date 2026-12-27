import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/widgets/audio_input.dart';

class SharedAudioMenu extends StatelessWidget {
  final bool enabled;

  const SharedAudioMenu({Key? key, this.enabled = true}) : super(key: key);

  Future<void> _openMenu(BuildContext context) async {
    try {
      // Reload on every open so newly started apps and changes in other windows appear.
      final info = await AudioInput.getDevicesInfo(true, false);
      if (!context.mounted) return;
      final devices = info['devices'] as List<String>;
      final current = info['current'] as String;
      final button = context.findRenderObject() as RenderBox;
      final overlay = Overlay.of(context).context.findRenderObject() as RenderBox;
      final origin = button.localToGlobal(Offset.zero, ancestor: overlay);
      final selected = await showMenu<String>(
        context: context,
        position: RelativeRect.fromRect(
          Rect.fromLTWH(origin.dx, origin.dy + button.size.height,
              button.size.width, 0),
          Offset.zero & overlay.size,
        ),
        items: [
          PopupMenuItem<String>(
            enabled: false,
            child: Text(translate('All connected viewers')),
          ),
          const PopupMenuDivider(),
          ...devices.map((device) => CheckedPopupMenuItem<String>(
                value: device,
                checked: device == current,
                child: Text(AudioInput.deviceLabel(device),
                    maxLines: 2, overflow: TextOverflow.ellipsis),
              )),
        ],
      );
      if (selected != null && selected != current) {
        await AudioInput.setDevice(selected, true, false);
      }
    } catch (error) {
      debugPrint('Unable to change shared audio: $error');
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          content: Text(translate('Unable to change shared audio')),
        ));
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return OutlinedButton.icon(
      onPressed: enabled ? () => _openMenu(context) : null,
      icon: const Icon(Icons.volume_up_outlined, size: 18),
      label: Text(translate('Shared audio')),
    );
  }
}
