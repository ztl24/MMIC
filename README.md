# MMIC · Franka 抓娃娃机

用 Xbox 手柄操控 Franka 机械臂，手动完成瞄准、升降、合爪和放置。游戏提供标准、冰面、弹簧、太空、延迟和泥沼六档手感。六档都能单独触发回原点，抓取后由操作者决定下一步。

## 在 Windows 上离线试玩

在仓库根目录打开 PowerShell。首次构建需要 Rust Nightly，启动脚本会在缺少发布程序时编译。

```powershell
.\franka-control\manual.cmd
```

浏览器打开[游戏面板](http://127.0.0.1:7317/)后，等到显示“手动操作”。按住 W 平移，松开并停稳后按 F 下降。松开 F，等夹爪停稳后长按 **H 半秒**，观察夹爪先上升再平移。按 **空格** 可取消回程，按 **X** 退出。默认入口使用键盘模拟，全程不连接机械臂和夹爪。

## 选择入口

| 用途 | 从仓库根目录运行 | 输入来源 |
|---|---|---|
| 离线键盘试玩 | `.\franka-control\manual.cmd` | 网页键盘 |
| 离线手柄试玩 | `.\franka-control\manual.cmd --pad` | Xbox 手柄 |
| 实机游戏 | `.\franka-control\manual.cmd --live` | Xbox 手柄，网页只读 |

**实机入口会连接机械臂和夹爪。** 运行前请阅读[运行前提](franka-control/README.md#运行前提)。程序没有桌面或场地限位，部分模式松杆后仍有余动。

游戏中长按 **A** 半秒回到本次控制会话的起始 XYZ，按 **RB** 取消。回程保持当前朝向、夹爪开合、模式、计分和计时。独立 `xbox` 直控和 `XboxArm` 模拟示例中，**A 会启动前进**。

## 文档

| 想了解什么 | 从哪里开始 |
|---|---|
| 如何编译、操作夹爪、选档和处理故障 | [使用说明](franka-control/README.md) |
| 回原点、手感模型、工程监测和离线测试 | [手动游戏开发报告](franka-control/Franka手动游戏_开发报告.md) |
| 六档响应曲线、满速对照试验和回程路径 | [控制原理与离线试验 PDF](Franka机械臂六种手动模式与自动控制基础.pdf) |
| 手柄有连接却没有动作时如何排查 | [Xbox 手柄故障排查记录](franka-control/Franka机械臂Xbox手柄故障排查与解决记录.md) |
| 独立的 Python 手柄映射与模拟 | [XboxArm](XboxArm/README.md) |
