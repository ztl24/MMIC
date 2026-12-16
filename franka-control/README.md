# franka-control

通过 Rust（`franka_rust` + `robot_behavior`）经 Franka Control Interface（FCI）直接控制 Franka Panda 机械臂。没有网页、HTTP 服务或前端 UI；只有终端程序。Xbox 蓝牙手柄直接控制末端平移和旋转，另有键盘 WASD 终端模式。

## 运行前提

- 电脑有线网卡“以太网”已设为静态 IP `172.16.0.1/24`，机械臂控制器为 `172.16.0.2`。
- Windows 防火墙允许入站 UDP `61337`（FCI 状态流）。
- 电源计划为“高性能”（1 kHz 控制循环需要）。
- 机械臂已上电，Desk（`https://172.16.0.2`）已登录并激活 FCI，弹窗保持打开。
- 已松开刹车、拉起/松开用户停使能装置，底座指示灯为蓝色常亮，`robot_mode` 为 `Idle`。
- **工作空间清空，急停装置触手可及；任何时候以实体急停为最高优先级。**

## 手柄离线测试

在 Windows 上只连接一个 Xbox 手柄，先退出其他控制程序。运行 `.\target\release\franka-control.exe pad-test`，不需要 IP，不连接机械臂或夹爪。松开所有输入，确认 `fresh=true armed=true`，推摇杆后应看到坐标变化和 `simulated_motion=true`，按 X 退出，最长 90 秒。离线结果仅验证手柄与控制计算。

## Xbox 直接控制（无 UI）

```powershell
cd C:\Users\21934\Desktop\junior_1\MMIC\franka-control
.\target\release\franka-control.exe xbox 172.16.0.2
```

程序在终端等待蓝牙手柄连接，然后直接进入 FCI 笛卡尔速度控制。每次启动控制前会读取 `robot_mode`：若处于 `Reflux` 等异常锁定状态，自动调用 Franka 原生的 `automatic_error_recovery()` 清除锁定并等待回到 `Idle`；已经是 `Idle` 时不发任何额外指令。恢复命令本身不产生运动。Windows 版由后台线程通过 XInput 读取单个手柄，无需 Python 或 pygame。启动后先让摇杆、扳机和按键回中。断开连接后不会切换到其他手柄，用键盘 Q 退出，重新连接后再启动。按 `X` 或终端 `Q / Esc / Ctrl+C` 平滑减速并退出。

| 手柄输入 | 动作 |
|---|---|
| 左摇杆 LS 上 / 下 | 基座系前进 / 后退（+X / −X） |
| 左摇杆 LS 左 / 右 | 基座系左移 / 右移（+Y / −Y） |
| 右摇杆 RS 上 / 下 | 绕工具局部 X 轴正转 / 反转 |
| 右摇杆 RS 左 / 右 | 绕工具局部 Y 轴正转 / 反转 |
| RT / LT | 绕工具局部 Z 轴正转 / 反转（模拟量，同时按抵消） |
| `Y`（按住） | 沿基座系 **+Z 竖直向上抬起**；长按持续上升，松开后目标速度归零并平滑停止 |
| 松开 / 回中 / 手柄断连 | 目标速度置零，平滑减速并保持位置 |
| `X` | 目标速度置零，减速结束后退出 |

### A / B 自动流程

按参考包 `MMIC\XboxArm\mapping.py` 实现：

- 启动/自动返回后必须先松开全部摇杆、A/B、LT/RT，`armed` 才生效。
- MANUAL 已就绪时 **A 新按下且 B 未按住**：记录当前末端位置和工具局部 +Z 轴（`O_T_EE` 第 3 列）作为固定前进方向，进入 `ADVANCE`，以当前线速度沿该方向持续前进，松开 A/摇杆也不会停。
- `ADVANCE` 超时 10 s；**B 新按下**后停止平移，进入 `CLOSING`。
- MANUAL 中单独按 B、未记录起点时无动作；A+B 同时按不启动自动流程；B 按住期间手动输入被抑制。
- `CLOSING`：向 Franka Hand 发送一次阻塞式 `grasp(width=0, speed=0.1 m/s, force=20 N)`，由独立低优先级线程执行，不占用 1 kHz 机械臂控制回调。`grasp` 返回成功后进入 `RETURN` 并保持夹持，超时 5 s。
- 夹爪地址默认与机械臂 IP 相同，可用 `FRANKA_GRIPPER_IP` 覆盖。若未检测到 Franka Hand，则在 `CLOSING` 等待 0.4 s 后按无夹爪模式进入 `RETURN`。
- `RETURN`：保持姿态沿 `-axis` 返回记录的起点，用剩余距离的保守制动曲线限制目标速度并在 0.1 mm 容差内结束；偏离直线超过 0.1 mm、越过起点或超过 12 s 则进入 STOP。
- 回到起点后保持夹持并回到 MANUAL，必须先让全部输入回中才重新接受手动控制；没有自动张开夹爪动作。
- 自动期间忽略摇杆、扳机、肩键、Y 和重复 A；只有 X、断连/样本过期、位姿无效或阶段超时/夹爪错误会进入 STOP。X、终端退出或 STOP 会平滑减速并退出控制会话，同时请求停止夹爪。
- `Y` 仅在手动阶段生效：按住时目标线速度增加基座系 `+Z` 分量 `MAX_VERTICAL_SPEED_M_S`（默认 `3 cm/s`），可与左/右摇杆的 X/Y 平移叠加；松开 Y 后 Z 目标归零，经加速度/Jerk 曲线平滑停止。自动阶段不响应 Y。`LB/RB` 不动作。

默认控制参数在 [src/xbox.rs](src/xbox.rs) 顶部常量中直接修改：线速度 `3 cm/s`、竖直抬升速度 `3 cm/s`、线加速度 `15 cm/s²`、角速度 `12 °/s`、角加速度 `30 °/s²`、摇杆死区 `12%`、夹爪速度/夹持力以及 A/B 超时等。速度指令带加速度/Jerk 命令整形以避免自行触发不连续保护，这不是安全联锁。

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

保留的只有让手动控制可用的基本逻辑：输入到目标速度的映射、松手归零、加速度/Jerk 命令整形、Xbox `X`/键盘退出时减速到零，以及手柄样本过期时手动模式把目标当作回中。另有按参考包实现的 A/B 自动流程及其阶段超时。机械臂自身的碰撞、力矩、笛卡尔反射、关节不连续、通信约束、用户停和实体急停完全没有被绕过。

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

## FCI 通信诊断

Windows 版普通 `xbox` 和 `pad-test` 共用 XInput 输入和控制计算。旧 Python 桥接仅用于下表中的两项 SDL 对照测试，需安装 pygame。诊断版与常规版可以分目录构建。

```powershell
cargo build --release --locked --features fci-timing --target-dir target/diagnostic
```

诊断版的 `wasd`、`xbox` 仍然可以控制机械臂，并保留原来的自动恢复逻辑。只有下列 `probe-zero` 子命令限定为六轴零速度。它会进入真实 FCI 控制，请先确认工作空间清空、现场有人值守、急停可用、机械臂静止且处于 Idle。每次仅选一项，发生错误后停止并检查现场。

| 诊断版参数 | 约 6 秒内的负载 |
|---|---|
| `probe-zero baseline 172.16.0.2` | 仅控制通信 |
| `probe-zero xinput 172.16.0.2` | 使用 Windows 普通 Xbox 模式的 XInput 读取线程 |
| `probe-zero xbox-noaudio 172.16.0.2` | 旧版 pygame 桥接，关闭混音器 |
| `probe-zero xbox 172.16.0.2` | 复现旧版的手柄和混音器负载 |

四项测试均忽略运动输入，不连接夹爪、不修改碰撞参数、不自动恢复。测试只模拟输入负载，未执行常规摇杆或键盘运动逻辑。

启用 `fci-timing` 后，控制结束时在当前目录输出 `fci-*.log` 和 `fci-*.csv`。汇总覆盖全部回调，CSV 保存最后 8192 次。首次回调的成功率保留在 CSV 中，汇总从第二次开始。成功率是机器人报告的滚动值。电脑回调间隔、机器人状态序号对应的时间差、回调主体耗时分别为 `local_gap_us`、`robot_period_us`、`callback_ns`。跳过状态序号可能源于库合并积压状态。回调主体耗时不含底层收发、诊断记录和控制会话清理。如果最后一次等待在库内直接失败，CSV 中不会出现下一条回调记录。

## 说明

- FCI 是 1 kHz 控制接口。`franka_rust` 在 Windows 上不是硬实时系统；程序启动时会尝试提升进程/控制线程优先级，XInput 由独立线程轮询，实时回调仅从原子变量读取手柄状态。Windows 调度或网络抖动仍可能触发原生 `CommunicationConstraintsViolation` 保护停止，这是观察原生安全机制的直观入口。
- 长期可靠的实时控制建议使用带 PREEMPT_RT 内核的 Linux 主机。
- 本项目仅用于安全测试/实验，不替代机械臂原有安全系统。
