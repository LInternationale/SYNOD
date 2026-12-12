"""Drive the real terminal and session while Git waits for an explicit release."""

import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest


F1, F2, F3, F4 = b"\x1bOP", b"\x1bOQ", b"\x1bOR", b"\x1bOS"
ESC, ENTER, CTRL_C = b"\x1b", b"\r", b"\x03"
UP, DOWN, RIGHT = b"\x1b[A", b"\x1b[B", b"\x1b[C"
PAGE_DOWN, HOME, END = b"\x1b[6~", b"\x1b[H", b"\x1b[F"
CSI = re.compile(rb"\x1b\[[\x20-\x3f]*[\x40-\x7e]")
TIMEOUT = 20

# The endpoint appears after fixture creation and before the sync worker starts.
GIT = """#!/bin/sh
root="$SYNOD_TEST_TERMINAL_ROOT"
case "$2:$4" in
    */repo.git:fetch)
        if [ -f "$root/state/runtime/endpoint.json" ] && [ -p "$root/gate" ]; then
            IFS= read -r response < "$root/gate" || exit 1
        fi ;;
esac
exec "$SYNOD_TEST_GIT" "$@"
"""


class SlowFetch(unittest.TestCase):
    def start(self, *, letter=False, rows=19, columns=82):
        temp = tempfile.TemporaryDirectory(prefix="synod-terminal-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        for name in ("code", "paper"):
            folder = self.root / "work" / name
            folder.mkdir(parents=True)
            (folder / "notes.txt").write_text(name, encoding="utf-8")
        os.mkfifo(self.root / "gate", 0o600)
        wrapper = self.root / "bin" / "git"
        wrapper.parent.mkdir()
        wrapper.write_text(GIT, encoding="utf-8")
        wrapper.chmod(0o700)
        real_git = shutil.which("git")
        self.assertIsNotNone(real_git)
        self.env = {
            key: os.environ[key]
            for key in ("LANG", "LLVM_PROFILE_FILE", "DYLD_LIBRARY_PATH", "LD_LIBRARY_PATH")
            if key in os.environ
        }
        self.env.update(
            PATH=str(wrapper.parent) + os.pathsep + os.environ["PATH"],
            HOME=str(self.root),
            TERM="xterm-256color",
            GIT_ALLOW_PROTOCOL="file",
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            SYNOD_TEST_GIT=os.path.abspath(real_git),
            SYNOD_TEST_TERMINAL_ROOT=str(self.root),
        )
        if letter:
            self.env["SYNOD_TEST_CACHED_LETTER"] = "1"
        self.output = bytearray()
        self.master, slave = pty.openpty()
        self.addCleanup(os.close, self.master)
        try:
            size = struct.pack("HHHH", rows, columns, 0, 0)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, size)
            self.app = subprocess.Popen(
                [sys.argv[1], "--nocapture", "--exact", "isolated_terminal"],
                cwd=self.root,
                env=self.env,
                stdin=slave,
                stdout=slave,
                stderr=slave,
                start_new_session=True,
            )
            self.addCleanup(self.reap)
        finally:
            os.close(slave)
        self.wait_for(self.connect_gate, "Git waiting on the fetch gate")
        self.expect("公告板")
        self.main = self.git("rev-parse", "main")

    def reap(self):
        if self.app.poll() is None:
            # Cleanup closed any held pipe. Let the host unlink its own socket.
            try:
                os.write(self.master, CTRL_C * 2)
                self.app.wait(timeout=5)
                return
            except (OSError, subprocess.TimeoutExpired):
                pass
            try:
                os.killpg(self.app.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            self.app.wait(timeout=TIMEOUT)

    def connect_gate(self):
        path = self.root / "gate"
        try:
            fd = os.open(path, os.O_WRONLY | os.O_NONBLOCK)
        except OSError as error:
            if error.errno == errno.ENXIO:
                return False
            raise
        self.gate = os.fdopen(fd, "wb", buffering=0)
        self.addCleanup(self.gate.close)
        path.unlink()
        return True

    def release(self):
        self.assertEqual(self.git("rev-parse", "main"), self.main)
        self.gate.write(b"go\n")
        self.gate.close()

    def git(self, *args):
        return subprocess.check_output(
            [self.env["SYNOD_TEST_GIT"], "-C", self.root / "remote.git", *args],
            env=self.env,
            encoding="utf-8",
            timeout=TIMEOUT,
        ).strip()

    def text(self):
        # Diff frames can skip spaces and redraw the caret after every character.
        plain = CSI.sub(b"", self.output).decode("utf-8", "replace")
        return plain.replace(" ", "").replace("▏", "")

    def wait_for(self, ready, description):
        deadline = time.monotonic() + TIMEOUT
        while not ready():
            if time.monotonic() >= deadline:
                self.fail(f"Timed out waiting for {description}: {self.text()[-400:]!r}")
            if select.select([self.master], [], [], 0.05)[0]:
                try:
                    chunk = os.read(self.master, 65536)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    chunk = b""
                if not chunk:
                    self.fail(f"Terminal closed before {description}: {self.text()[-400:]!r}")
                self.output.extend(chunk)

    def expect(self, text):
        self.wait_for(lambda: text in self.text(), text)

    def press(self, keys, text):
        self.output.clear()
        os.write(self.master, keys)
        self.expect(text)

    def finish(self):
        self.press(CTRL_C, "testresult:ok")
        self.assertIn(b"\x1b[?1049l", self.output)
        self.assertEqual(self.app.wait(timeout=TIMEOUT), 0)

    def test_save_while_typing(self):
        self.start()
        self.press(F1, "标题")
        self.press(b"ABC", "ABC")
        self.press(F1, "正在保存")
        self.press("草".encode(), "草")
        self.press(F1, "下一版")
        self.press("稿".encode(), "稿")
        self.press(F1 + ESC, "保存后返回")
        self.release()
        self.expect("公告板")

        def uploaded():
            branches = self.git("for-each-ref", "--format=%(refname)", "refs/heads/drafts")
            if not branches:
                return False
            [branch] = branches.splitlines()
            letter = branch.split("/")[-2]
            blob = self.git("show", f"{branch}:letters/{letter}/envelope.json")
            return json.loads(blob)["title"] == "ABC草稿"

        self.wait_for(uploaded, "last requested draft on one branch")
        self.finish()
        self.assertEqual(self.git("rev-parse", "main"), self.main)

    def test_cached_read_and_task(self):
        self.start(letter=True)
        self.press(b"/", "搜索")
        self.press(b"Timeline", "Timeline")
        self.press(ENTER, "完成")
        self.press(b" ", "■")
        self.press(ENTER, "可继续勾选")
        self.press(ENTER + PAGE_DOWN, "↑↓")
        self.press(b"\t", "查看任务队列")
        self.press(ENTER, "任务队列")
        self.press(ESC, "正文")
        self.expect("line08")
        self.press(ESC, "提交后返回")
        self.release()
        self.expect("公告板")
        self.wait_for(
            lambda: "MarkedCompleted" in self.git("log", "-1", "--format=%B", "main"),
            "one published completion",
        )
        self.finish()
        count = self.git("rev-list", "--first-parent", "--count", self.main + "..main")
        self.assertEqual(count, "1")

    def test_narrow_workspace_mouse_target(self):
        self.start(rows=16, columns=28)
        self.press(F2, "保存工作")
        self.assertNotIn("获取更新", self.text())
        self.press(b"\t" + RIGHT * 3, "获取更新")
        # The second visible 12-column cell on the action row is now F4.
        self.press(b"\x1b[<0;17;15M\x1b[<0;17;15m", "正在检查更新")
        self.press(UP + END, "notes.txt")
        self.press(HOME, "code")
        self.press(ESC, "公告板")
        self.release()
        self.finish()
        self.assertEqual(self.git("rev-parse", "main"), self.main)
        self.assertFalse(self.git("for-each-ref", "--format=%(refname)", "refs/heads/work"))

    def test_workspace_retains_original_target(self):
        self.start()
        self.press(F4, "偏好")
        self.press(RIGHT * 2, "切换标签")
        self.press(DOWN, "子工作区状态")
        self.press(b" ", "自动同步")
        self.press(ESC, "切换分类")
        self.press(ESC, "公告板")
        self.press(F2, "自动同步")
        self.press(b" ", "仅手动")
        self.press(F4, "正在检查更新")
        self.press(ESC, "公告板")
        self.press(F2, "保存工作")
        self.press(F3, "正在提交工作")
        self.press(UP + DOWN + DOWN, "paper")
        self.release()
        self.expect("有未保存的修改")
        self.expect("code")
        self.press(F2, "正在保存并提交")
        self.expect("提交到共享工作区")
        self.press(ESC, "公告板")
        self.finish()
        self.assertEqual(self.git("show", "main:workspace/code/notes.txt"), "code")
        paths = self.git("ls-tree", "-r", "--name-only", "main", "--", "workspace")
        self.assertNotIn("paper", paths)


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]], verbosity=2)
