# 绿启 · 桌面便携启动器

Lucy/Rolan 形态的桌面启动面板 + 绿色软件便携运行引擎。Rust + egui，单文件 exe，免安装、不写注册表。仅在线升级会联网检查 GitHub Release（启动时自动检查，也可在设置里手动检查），其余功能离线可用。

**升级方法**：v0.4.8 起支持在线升级——启动时自动检查 GitHub 最新 Release，
设置（⚙）里可一键升级并重启，`apps/`、`data/` 不动，替换失败自动回滚。
更早版本需手动覆盖一次 `launcher.exe`。启动后窗口标题应显示对应版本号，
标题不对说明跑的还是旧版。

## 功能

- 分组 / 标签 / 图标网格，搜索支持拼音关键字
- 拖拽程序、文件夹、文件到面板添加；右键移除 / 打开文件位置
- **拖拽安装包自动变便携包**：把 Inno Setup 或 NSIS 安装包 exe 直接拖进面板，
  自动提取到 `apps/<包名>/app/` 并生成 manifest（AppData/Temp 重定向到包内 data），
  点图标就能跑，不用先安装。普通程序 exe 拖入仍是添加快捷方式。
- 启动普通程序、文件夹、文件、网址、系统动作（锁屏、控制面板、环境变量）
- 便携软件包：按 `apps/<软件>/manifest.toml` 准备数据目录和环境变量后启动
- 深浅主题、图标大小、运行状态指示、启动次数统计
- 配置存 `data/launcher.json`，全部相对路径，整个目录可移动（可放 U 盘在其它电脑运行已提取的便携包）
- 边沿自动隐藏、仅托盘显示、最小化/关闭到托盘、可配置全局快捷键唤起（默认 Alt+Space）
- 在线升级：检查 GitHub Release、一键下载替换并重启、失败回滚

### 拖拽提取的边界

- Inno Setup 包在进程内提取；NSIS 包用内嵌官方 7-Zip 提取，
  提取后会清掉 `$PLUGINSDIR` 临时目录和卸载程序。
- 提取只是把文件解出来，不执行安装脚本。靠脚本写注册表、装服务/驱动、
  或在安装时生成配置文件的软件，提取后可能缺东西或跑不起来，这类还是得正常安装。
- NSIS 包里 `$_23_` 这类变量目录装的是真文件（插件等），会保留原样，
  但软件未必能认出里面的东西。

## 便携软件包结构

```text
apps/ExampleApp/
├─ manifest.toml
├─ app/            # 软件本体
├─ runtime/        # 便携运行库（可选）
└─ data/           # 配置与数据（自动创建）
```

manifest 示例见 `apps/ExampleApp/manifest.toml.example`。

## 内嵌第三方工具与授权

- Inno Setup 提取在进程内完成（`inno` crate），不释放、不启动任何外部提取工具。
- 7-Zip 26.07 官方完整版控制台 `7z.exe` + `7z.dll`（NSIS 提取；精简版 7za 不支持 NSIS 格式），
  取自 7-zip.org 下载页链接的官方 `7z2607-x64.exe`，内嵌于 exe，运行时释放到 `data/tools/`。
  7-Zip 版权归 Igor Pavlov，主体为 GNU LGPL（部分代码为 BSD 2/3-clause，7z.dll 含 unRAR 限制条款），
  完整授权见 `assets/7-Zip-License.txt`（运行时也会释放到 `data/tools/7-Zip-License.txt`），
  源码见 https://www.7-zip.org/ 。

## 构建

```bash
./package.sh   # Windows 版：cargo-xwin + x86_64-pc-windows-msvc 目标，打包到 dist/green-launcher/
```

注意：Windows 版请用 MSVC 目标构建。

## 路线图

功能路线图见 GitHub Issues（Roadmap #10）：MSI 提取、zip/7z 拖入导入、
提取安全防护、真实程序图标、HKCU 注册表快照、配置文件搬运、配置导出/导入、
单实例与开机自启、便携包更新检查等。

构建注意：交叉编译时 PATH 需含 llvm-rc 所在目录，否则 exe 图标资源不会嵌入。
