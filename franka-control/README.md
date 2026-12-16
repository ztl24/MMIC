# franka-control

通过 Rust（`franka_rust` + `robot_behavior`）经 Franka Control Interface（FCI）直接控制 Franka Panda 机械臂。没有网页、HTTP 服务或前端 UI；只有终端程序。Xbox 蓝牙手柄直接控制末端平移和旋转，另有键盘 WASD 终端模式。

## 运行前提

- 电脑有线网卡“以太网”已设为静态 IP `172.16.0.1/24`，机械臂控制器为 `172.16.0.2`。
- Windows 防火墙允许入站 UDP `61337`（FCI 状态流）。
- 电源计划为“高性能”（1 kHz 控制循环需要）。
- 机械臂已上电，Desk（`https://172.16.0.2`）已登录并激活 FCI，弹窗保持打开。
- 已松开刹车、拉起/松开用户停使能装置，底座指示灯为蓝色常亮，`robot_mode` 为 `Idle`。
- **工作空间清空，急停装置触手可及；任何时候以实体急停为最高优先级。**

## Xbox 直接控制（无 UI）

```powershell
cd C:\Users\21934\Desktop\junior_1\MMIC\franka-control
.\target\release\franka-control.exe xbox 172.16.0.2
```

程序在终端等待蓝牙手柄连接，然后直接进入 FCI 笛卡尔速度控制。每次启动控制前会读取 `robot_mode`：若处于 `Reflux` 等异常锁定状态，自动调用 Franka 原生的 `automatic_error_recovery()` 清除锁定并等待回到 `Idle`；已经是 `Idle` 时不发任何额外指令。恢复命令本身不产生运动。蓝牙手柄由 `xbox_bridge.py`（Python + pygame，50 Hz 低优先级后台进程）读取；需要 PATH 中的 `python` 带 pygame，也可用环境变量 `FRANKA_PYTHON` 指定解释器。按 `X` 或终端 `Q / Esc / Ctrl+C` 平滑减速并退出。

| 手柄输入 | 动作 |
|---|---|
| 左摇杆 LS 上 / 下 | 基座系前进 / 后退（+X / −X） |
| 左摇杆 LS 左 / 右 | 基座系左移 / 右移（+Y / −Y） |
| 右摇杆 RS 上 / 下 | 绕工具局部 X 轴正转 / 反转 |
| 右摇杆 RS 左 / 右 | 绕工具局部 Y 轴正转 / 反转 |
| RT / LT | 绕工具局部 Z 轴正转 / 反转（模拟量，同时按抵消） |
| 松开 / 回中 / 手柄断连 | 目标速度置零，平滑减速并保持位置 |
| `X` | 目标速度置零，减速结束后退出 |

参考包 `MMIC\XboxArm` 中 A/B 自动抓取需要夹爪反馈，本机未接夹爪，因此 `A/B/Y` 不动作。

默认控制参数在 [src/xbox.rs](src/xbox.rs) 顶部常量中直接修改：线速度 `3 cm/s`、线加速度 `15 cm/s²`、角速度 `12 °/s`、角加速度 `30 °/s²`、摇杆死区 `12%`。速度指令带加速度/Jerk 命令整形以避免自行触发不连续保护，这不是安全联锁。

## WASD 终端控制

```powershell
.\target\release\franka-control.exe wasd 172.16.0.2
```

| 按键 | 动作（基座系） |
|---|---|
| `W` / `S` | 前进 / 后退（+X / −X） |
| `A` / `D` | 左移 / 右移（+Y / −Y） |
| 松开按键 | 目标速度置零，平滑减速并保持位置 |
| `Q` / `Esc` / `Ctrl+C` | 目标速度置零，减速结束后退出 |

速度/加速度同样在 [src/wasd.rs](src/wasd.rs) 顶部常量修改（默认 `10 cm/s`、`0.15 m/s²`）。只控制基座系 X/Y 速度，保持高度和姿态。`wasd` 启动前也会自动清除 `Reflux` 等异常锁定状态。

## 已删除的额外软件防护

为便于直接观察 Franka 原生安全机制，以下自加逻辑已全部移除：

- 整个网页控制台 `ui` 子命令、HTTP API、HTML/JS/CSS、浏览器心跳与多客户端输入租约
- UI 可调参数、预设、状态面板、轨迹图、Xbox 模拟图形
- WASD / Xbox 的软件行程软限位（原 ±20 cm）及边界减速
- 单次会话最长时间（原 120 s）
- 键盘按键陈旧超时（原 800 ms）与网页输入超时/心跳超时
- 启动前 `robot_mode == Idle`、关节速度静止等软件预检（交给 FCI 控制器和机器人原生状态机拒绝或响应）
- 控制会话的 arm/disarm/recover 按钮与状态轮询；需要恢复时手动执行 `recover` 子命令

保留的只有让手动控制可用的基本逻辑：输入到目标速度的映射、松手归零、加速度/Jerk 命令整形、Xbox `X`/键盘退出时减速到零，以及手柄样本过期时把目标当作回中。机械臂自身的碰撞、力矩、笛卡尔反射、关节不连续、通信约束、用户停和实体急停完全没有被绕过。

## 状态与恢复

```powershell
# 只读状态（不会使能运动）
.\target\release\franka-control.exe status 172.16.0.2

# 更详细的状态、碰撞/外力/错误信息
.\target\release\franka-control.exe raw 172.16.0.2

# 清除 Reflex（碰撞/通讯约束/不连续保护停止），不产生运动指令
.\target\release\franka-control.exe recover 172.16.0.2
```

如果运动被保护性中止，`raw` 里的 `robot_mode` 会显示 `Reflux`，`last_motion_errors` 会给出原因（例如 `CartesianReflex`、`CommunicationConstraintsViolation`、`JointMotionGeneratorVelocityDiscontinuity`）。先物理检查现场，再执行 `recover`。

## 说明

- FCI 是 1 kHz 控制接口。`franka_rust` 在 Windows 上不是硬实时系统；程序启动时会尝试提升进程/控制线程优先级，Xbox 桥接以低优先级 50 Hz 运行，实时回调中不加锁、不分配堆内存。Windows 调度或网络抖动仍可能触发原生 `CommunicationConstraintsViolation` 保护停止，这是观察原生安全机制的直观入口。
- 长期可靠的实时控制建议使用带 PREEMPT_RT 内核的 Linux 主机。
- 本项目仅用于安全测试/实验，不替代机械臂原有安全系统。
