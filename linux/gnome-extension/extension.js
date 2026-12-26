// Tells Caprec which windows are on screen and which one is in front: Wayland tells no app, and Live
// control must know it to stay out of terminals, password managers and permission windows.
// Served on GNOME Shell's own bus name, so no other program can answer in its place, and answered
// only to the program named in metadata.json (its path can only be written by the administrator).

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import IBus from 'gi://IBus';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const PATH = '/ai/daho/caprec/Windows';
// Look: windows are (number, app id and categories, app name, title, pid, x, y, width, height), topmost first.
// `front` and `under` are places in that list, or -1 for none; `under` is what a click at (x, y)
// would land on, -2 for the desktop's own bar, menus and notifications. `field` is the kind of text
// field that has the keyboard (IBus.InputPurpose: 8 password, 9 PIN, 10 terminal).
// All places are in points; `scale` is what one point is in pointer movement.
const INTERFACE = `<node><interface name="ai.daho.caprec.Windows">
  <method name="Look">
    <arg type="d" direction="in" name="x"/><arg type="d" direction="in" name="y"/>
    <arg type="a(tsssiiiii)" direction="out" name="windows"/>
    <arg type="i" direction="out" name="front"/><arg type="i" direction="out" name="under"/>
    <arg type="(dd)" direction="out" name="pointer"/><arg type="d" direction="out" name="scale"/>
    <arg type="u" direction="out" name="field"/>
  </method>
  <method name="StepBack"/>
  <method name="Copy"><arg type="s" direction="in" name="text"/></method>
</interface></node>`;

export default class CaprecExtension extends Extension {
    enable() {
        this._object = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._object.export(Gio.DBus.session, PATH);
    }

    disable() {
        this._object.unexport();
        this._object = null;
    }

    async LookAsync([x, y], invocation) {
        await this._answer(invocation, () => new GLib.Variant('(a(tsssiiiii)ii(dd)du)', this._look(x, y)));
    }

    /** Give the keyboard back to the window behind Caprec's own. */
    async StepBackAsync(_args, invocation) {
        await this._answer(invocation, pid => {
            if (global.display.focus_window?.get_pid() === pid)
                this._windows().find(w => w.get_pid() !== pid && w.get_window_type() === Meta.WindowType.NORMAL)?.activate(global.get_current_time());
            return null;
        });
    }

    /** Put text on the clipboard: an app can only do it itself by taking the focus. */
    async CopyAsync([text], invocation) {
        await this._answer(invocation, () => {
            St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, text);
            return null;
        });
    }

    async _answer(invocation, reply) {
        try {
            const pid = await this._caller(invocation);
            // Locked, in the overview, in a menu, or a dialog of the desktop's own is open: no app is in front.
            if (Main.sessionMode.isLocked || Main.actionMode !== Shell.ActionMode.NORMAL)
                throw new Error('the desktop itself is in front');
            invocation.return_value(reply(pid));
        } catch (e) {
            invocation.return_dbus_error('ai.daho.caprec.Error', e.message);
        }
    }

    /** The caller's process, when it is Caprec. */
    async _caller(invocation) {
        const answer = await new Promise((resolve, reject) => Gio.DBus.session.call('org.freedesktop.DBus', '/org/freedesktop/DBus',
            'org.freedesktop.DBus', 'GetConnectionUnixProcessID', new GLib.Variant('(s)', [invocation.get_sender()]),
            new GLib.VariantType('(u)'), Gio.DBusCallFlags.NONE, 1000, null, (bus, result) => {
                try { resolve(bus.call_finish(result)); } catch (e) { reject(e); }
            }));
        const [pid] = answer.deepUnpack();
        // " (deleted)": the package was updated while the app runs.
        const program = GLib.file_read_link(`/proc/${pid}/exe`).replace(/ \(deleted\)$/, '');
        if (program !== this.metadata.program)
            throw new Error('not for this program');
        return pid;
    }

    /** The windows that can be seen, topmost first. */
    _windows() {
        const workspace = global.workspace_manager.get_active_workspace();
        return global.get_window_actors().reverse().map(actor => actor.meta_window)
            .filter(w => w && !w.minimized && w.located_on_workspace(workspace));
    }

    _look(x, y) {
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const windows = this._windows();
        const tracker = Shell.WindowTracker.get_default();
        const list = windows.map(w => {
            const app = tracker.get_window_app(w);
            const id = app && !app.is_window_backed() ? app.get_id().replace(/\.desktop$/, '') : '';
            const about = [id, w.get_wm_class() ?? '', app?.get_app_info()?.get_categories() ?? ''].filter(s => s).join(';');
            const {x: left, y: top, width, height} = w.get_frame_rect();
            return [w.get_id(), about, app?.get_name() ?? '', w.get_title() ?? '', w.get_pid(),
                ...[left, top, width, height].map(n => Math.round(n / scale))];
        });
        const [px, py] = global.get_pointer();
        const under = x < 0 ? -1 : this._under(x * scale, y * scale, windows);
        return [list, windows.indexOf(global.display.focus_window), under, [px / scale, py / scale], scale, this._field()];
    }

    /** The kind of text field that has the keyboard. GNOME keeps the last one's kind after the focus leaves it. */
    _field() {
        const input = Main.inputMethod;
        if (!input._currentFocus)
            return 0;
        return input._hints & IBus.InputHints.HIDDEN_TEXT ? IBus.InputPurpose.PASSWORD : input._purpose ?? 0;
    }

    _under(x, y, windows) {
        let actor = global.stage.get_actor_at_pos(Clutter.PickMode.REACTIVE, x, y);
        for (; actor; actor = actor.get_parent()) {
            if (actor instanceof Meta.WindowActor)
                return windows.indexOf(actor.meta_window);
            if (actor === global.window_group || actor === global.top_window_group)
                return -1;
        }
        return -2;
    }
}
