# balatro_rl

Balatro `1.0.1o` 的无界面规则模拟器（Rust 核心引擎 + Python PyO3 绑定）。

Rust 负责完整规则状态机、计分、双后端 RNG 与官方 Lua 差分验证；Python 通过 PyO3/maturin 调用单局模拟器接口（`Game`、`RunGame`）。

## 已实现

- 完整 Balatro `1.0.1o` 游戏内容：150 Joker、52 消耗品、32 Voucher、15 Deck、24 Tag、28 Boss（含 5 个 Ante 8 Showdown Boss）、15 Booster、8 Stake、20 个官方挑战与无溢出浮点 Endless 模式。
- 精确交错计分管线：`context.before` -> 逐张计分牌重触发与牌面触发 Joker -> 逐张留存手牌与 Mime/红蜡封重触发 -> 独立 Joker（Foil/Holo -> 主效果 -> Baseball -> Polychrome）-> 叠加 Observatory -> Plasma Deck / `chips_dollar_cap` -> 计分后 Glass 破碎与 Sixth Sense 销毁。
- 完整玩家动作集：出牌、弃牌、选盲/跳盲、重摇 Boss、任意背包阶段使用/出售消耗品与出售 Joker、商店购买/即买即用（`buy_and_use`）/重摇、补充包开包/选目标/跳过、Joker 与手牌重排（`move_joker`/`move_hand_card`/`sort_hand`）、通关 Ante 8 进入 Endless（`enter_endless`）。
- JSON 状态序列化/反序列化、确定性回放与状态哈希。
- 原生 `xoshiro256**` 与 LuaJIT/Balatro 兼容双 RNG 后端，以及 31 份基于本机 `1.0.1o` 官方 Lua 运行时生成的差分黄金向量。

## 快速开始

```bash
uv sync --all-extras
uv run maturin develop --release
uv run pytest
cargo test --workspace
```

单局示例：

```python
from balatro_rl import RunGame

run = RunGame(seed=42, stake="white", deck="red")
run.select_blind()
run.play([0, 1, 2, 3, 4])

# 官方随机序列回放
compat = RunGame.new_balatro("ABCDEFGH", stake="white", deck="red")
```

挑战与 Endless：

```python
challenge = RunGame.new_challenge(seed=42, challenge="c_omelette_1")
endless = RunGame.new_endless(seed=42, stake="white", deck="red")
```

## 官方 Lua 差分

所有 oracle 都可以直接读取本机 Balatro 可执行文件，也可以读取解包后的源码目录：

```bash
uv run --with lupa python tools/lua_run_oracle.py \
  --reference "C:/Program Files (x86)/Steam/steamapps/common/Balatro/Balatro.exe" \
  --mode init \
  --output crates/balatro_core/data/run_init_golden.json
```

`Balatro.exe` 内部是 LÖVE ZIP 归档。工具只把 `.lua` 文件解包到系统临时目录，不复制商业素材到仓库。

## 文档

- [差分测试说明](docs/DIFFERENTIAL.md)
- [RNG 兼容性](docs/RNG.md)
- [RNG 调用顺序](docs/RNG_CALL_ORDER.md)
- [内容覆盖](docs/CONTENT.md)
- [版本、指纹与已知边界](docs/VERSIONING.md)

## 远程开发与云端发布

在 Linux 开发机上安装 Git、GNU Make、Rustup 和 uv。首次执行 `make setup` 创建当前架构的 Python 3.12 环境，默认安装 CPU 版 PyTorch。执行 `make check` 重建扩展并运行 Rust 和 Python 检查。不要从其他主机复制虚拟环境或编译产物。

1. 提交并推送通过测试的代码，在干净的工作区执行 `make package`。产物位于 `dist/<完整提交哈希>/`，只包含源码压缩包和已绑定路径与 SHA-256 的训练笔记本。
2. 将该哈希目录整个上传到 `MyDrive/balatro_rl/releases/`。若开发机已挂载 Drive，可用 `make deploy DRIVE_ROOT=/挂载点/MyDrive/balatro_rl` 执行测试、打包和复制。已有发布目录会拒绝覆盖。
3. 等旧运行时停止写入后，在 Colab 打开发布目录里的 `colab_train.ipynb`。多个版本共用续训路径，发布本身不会触发训练。切换版本前确认检查点兼容，保留上次发布以便回退。

## PPO 训练

在支持 BF16 的高显存 GPU 运行时中从头运行发布版的各单元。仓库中的[模板](notebooks/colab_train.ipynb)保留旧版 Drive 根目录路径。发布版读取对应提交的源码包，在运行时本地编译。首次运行会复制 `runs/colab_blue_v4` 的最新和最佳检查点，后续只写入 `runs/v4_fixed`。不要同时在两个运行时训练同一目录。

[train.yaml](configs/train.yaml) 统一管理训练参数。Colab 按 `blue → purple → gold` 顺序续训，本地默认使用 `local`。配置中的旧运行名称用于定位原有检查点。

在本地完成上述构建并安装匹配设备的 PyTorch 后，可用小型白注配置从零训练。以下命令分别用于启动、续训和评估。

```bash
uv run --no-sync python -m balatro_rl.rl.train --config configs/train.yaml
uv run --no-sync python -m balatro_rl.rl.train --config configs/train.yaml --resume
uv run --no-sync python -m balatro_rl.rl.train --config configs/train.yaml --eval-only
```

本地配置设置 `use_lookahead: false`，保留 v3 统计特征，将 26 个模拟分数字段置零。旧 v3/v4 配置默认继续使用模拟得分。关闭 `use_v3_features` 的训练和评估自动跳过出牌模拟。续训与评估时保持原观测模式，切换模式请用新运行目录和 `init_checkpoint`。

## 当前边界

- 包含 Rust 向量化环境、战术求解器与可选的 PyTorch BC、PPO 和 ExIt 训练栈。
- 不包含图形界面、音频、商业素材、官方存档读写或 Mod API。
- 默认 `native` RNG 用于高性能模拟；官方种子回放请使用 `balatro_compat`。
