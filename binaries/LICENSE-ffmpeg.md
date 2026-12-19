# FFmpeg in Caprec

Caprec.app includes `ffmpeg` (Contents/MacOS/ffmpeg), a separate program from the FFmpeg project
(https://ffmpeg.org), version 9.1, built by `scripts/build-ffmpeg.sh` with only LGPL components
(no `--enable-gpl`, no `--enable-nonfree`).

FFmpeg is licensed under the GNU Lesser General Public License version 2.1 or later:
https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html

Source: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
(sha256 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433). The exact configure
options are in `scripts/build-ffmpeg.sh` in the Caprec repository; running it rebuilds FFmpeg with
the same enabled components and target architectures. The full LGPL-2.1 license text is included
in the app bundle as `LGPL-2.1.txt`.
