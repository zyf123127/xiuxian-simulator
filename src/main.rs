// 入口：窗口、主循环、场景分发、GF_DEBUG 自动驾驶冒烟
mod art;
mod cam;
mod charpanel;
mod data;
mod draw;
mod gallery;
mod game;
mod guide;
mod menu;
mod npc;
mod pixel;
mod save;
mod sounds;
mod ui;
mod world;

use game::{Game, Scene};
use macroquad::prelude::*;

// v1.9.10 诊断出口（仅 wasm）：panic 消息与场景变化经 index.html 注册的
// xx_dbg 插件回传 JS——wasm 陷阱在真机上此前完全不可见（F 冻结但 errlog 无
// 任何记录，无法区分"时钟停摆"与"Rust 陷阱/互斥锁中毒"），现在一张截图即可
// 读到 panic 原文；xx_state 供 ?tap= 自动回归断言"点按钮→进游戏"。
#[cfg(target_arch = "wasm32")]
mod xx_dbg {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn xx_panic(ptr: *const u8, len: i32);
        fn xx_state(code: i32);
        // v1.9.12 菜单自检三通道（与 index.html xx_dbg 插件成对出现）：
        // xx_click：Rust 每消费一次点击上报计数——JS 看门狗据此检测
        //   "触摸到达页面但游戏引擎未消费"（输入桥断开，v1.9.10/1.9.11 真机
        //   F 冻在 ~100/101 的现象层）并弹 DOM 大旗 + 自动重载。
        // xx_js_fr / xx_js_touches：Rust 反向读取 JS 帧时钟心跳年龄与 JS 侧
        //   累计触摸数，画进菜单自检面板——一张截图同时呈现 JS 视角与 Rust
        //   视角，桥断/时钟停摆/循环死亡一眼分辨。
        fn xx_click(n: i32);
        fn xx_js_fr() -> i32;
        fn xx_js_touches() -> i32;
        fn xx_alive(frame: i32);
    }

    /// wasm 陷阱可见化：panic 原文写入 errlog（[PANIC] 前缀）。须最先安装。
    pub fn install() {
        std::panic::set_hook(Box::new(|info| {
            let msg = format!("panic: {info}");
            unsafe { xx_panic(msg.as_ptr(), msg.len() as i32) };
        }));
    }

    /// v1.15.2 JS 反读 FF 计数（主 future 死亡判据的数据源）：frame() 调用
    /// 照常返回而 F 冻结 = 主 future 挂死（真机 v1.15.1 实测 F144/ok2810），
    /// JS 每秒采样 polls/pends：F 不动而 polls 增长 → 挂死实锤 → 自动重载
    /// 自愈（此前只能手动重进）。与心跳上报（每 8 帧不同：挂死后心跳也停）
    /// 互补——这里由 JS 主动拉取，不依赖 Rust 循环存活。
    #[no_mangle]
    pub extern "C" fn xx_ffp() -> i32 {
        macroquad::FF_POLLS.load(std::sync::atomic::Ordering::Relaxed) as i32
    }
    #[no_mangle]
    pub extern "C" fn xx_ffd() -> i32 {
        macroquad::FF_PENDS.load(std::sync::atomic::Ordering::Relaxed) as i32
    }

    pub fn state(code: i32) {
        unsafe { xx_state(code) };
    }

    pub fn click(n: i32) {
        unsafe { xx_click(n) };
    }

    pub fn js_fr() -> i32 {
        unsafe { xx_js_fr() }
    }

    pub fn js_touches() -> i32 {
        unsafe { xx_js_touches() }
    }

    /// 循环心跳：每 30 帧上报一次帧号。真机实证（v1.9.10/11/12 三张截图）：
    /// 首次真触摸会杀死 async 主循环（F 冻在点击当帧），而 frame() 照常返回、
    /// JS 心跳新鲜、无任何报错——JS 侧据此在 2.5 秒内识别死亡并自动重载
    /// （用户实测重载后必好：缓存热、秒开、循环存活）。
    pub fn alive(frame: i32) {
        unsafe { xx_alive(frame) };
    }

    /// v1.9.23 调试信息开关（默认关）：红十字/黄点/诊断行/自检面板等一切
    /// 排障绘制只在 ?dbg=1（JS 调 xx_set_debug）后出现；功能逻辑（点击计数、
    /// 菜单兜底、自动进入倒计时）不受开关影响。心跳/状态/点击上报照常
    /// （JS 侧看门狗依赖它们，与可见性无关）。
    pub static DEBUG_UI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    pub fn debug_on() -> bool {
        DEBUG_UI.load(std::sync::atomic::Ordering::Relaxed)
    }
}

// v1.16.10 字体外置（仅 wasm）：与 index.html 的 xx_font 插件成对出现（env 导入，
// wasm 实例化校验导入存在——JS 漏注册或 Rust 漏声明任一侧即实例化即败，与
// xx_storage/xx_dbg 同模式；三重成对断言见 verify_taptap_zip.py / 构建脚本）。
// JS 侧与 wasm 下载全并行 fetch font.ttf.deflate?v=GAME_VER：
//   xx_font_len：-1 = 仍在下载、-2 = 已失败（终态，xxFontFail 一次性置位无重试
//                ——boot 轮询遇 -2 立即 break 走 state(95)，见下方字体轮询块）、
//                N ≥ 0 = 就绪字节数
//   xx_font_read：把就绪字节写入 wasm 内存（ptr/len 由 Rust 分配，len 与
//                 xx_font_len 报告值一致）
#[cfg(target_arch = "wasm32")]
mod xx_font {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn xx_font_len() -> i32;
        fn xx_font_read(ptr: *mut u8, len: i32);
    }

    pub fn len() -> i32 {
        unsafe { xx_font_len() }
    }

    pub fn read(buf: &mut [u8]) {
        unsafe { xx_font_read(buf.as_mut_ptr(), buf.len() as i32) }
    }
}

// v1.16.37 文案外置（textpack.bin，仅 wasm）：与 index.html 的 xx_text 插件成对
// 出现（env 导入，wasm 实例化校验导入存在——JS 漏注册或 Rust 漏声明任一侧即实例化
// 即败，与 xx_font/xx_storage 同模式；三方成对断言见 verify_taptap_zip.py / 构建
// 脚本 / pack_taptap.py）。JS 侧与 wasm 下载全并行 fetch textpack.bin?v=GAME_VER：
//   xx_text_len：-1 = 仍在下载、-2 = 已失败（终态，xxTextFail 一次性置位无重试
//                ——boot 轮询遇 -2 立即 break 走 state(96)，语义与字体 -2 独立同构，
//                见下方文案轮询块）、N ≥ 0 = 就绪字节数
//   xx_text_read：把就绪字节写入 wasm 内存（ptr/len 由 Rust 分配，len 与
//                 xx_text_len 报告值一致）
#[cfg(target_arch = "wasm32")]
mod xx_text {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn xx_text_len() -> i32;
        fn xx_text_read(ptr: *mut u8, len: i32);
    }

    pub fn len() -> i32 {
        unsafe { xx_text_len() }
    }

    pub fn read(buf: &mut [u8]) {
        unsafe { xx_text_read(buf.as_mut_ptr(), buf.len() as i32) }
    }
}

/// JS → Rust 调试开关入口（?dbg=1 时 JS 在 wasm 就绪后调用）
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn xx_set_debug(on: i32) {
    xx_dbg::DEBUG_UI.store(on != 0, std::sync::atomic::Ordering::Relaxed);
}

fn window_conf() -> Conf {
    Conf {
        window_title: "凡人模拟·轮回模拟器".to_owned(),
        window_width: 1280,
        window_height: 720,
        // v1.6.0 B 清晰度：high_dpi 恒开。桌面端 miniquad 调 SetProcessDPIAware()，
        // 窗口按物理像素开窗 + 字形按 dpr 原生栅格。
        // v1.9.9 wasm 回退 dpr=1 制（像素风坐标制）：wasm 开 high_dpi 后，X5 真机
        // 上坐标在 wasm 内部被乘 dpr(3.25)（注入 1036→记录 3367，v1.9.8 真机数据），
        // 且 canvas/backing/JS 三处 dpr 捕获时点不一致（启动瞬间 vs 实时）无法对账；
        // 像素风版本（v1.5.x，wasm 未开 high_dpi）在该真机上验证可玩。本版 wasm
        // 关闭 high_dpi：JS dpi_scale() 恒 1，一切 dpi 乘除退化为空操作——本地 dpr=1
        // 环境与手机从构造上同构（本地过=手机过）。
        // v1.9.10 清晰度回补：dpr=1 制下手机端按 CSS 分辨率栅格被 GPU 放大 3.25×，
        // 真机反馈"画质变模糊"。由 index.html 在 bundle 加载前把 canvas 的
        // clientWidth/clientHeight getter 覆盖为真实 CSS 尺寸 ×SS（固定 3，确定性
        // 常数而非 devicePixelRatio，不破坏同构性）——miniquad 自身的启动路径据此
        // 把 backing 开到 CSS×3（与 v1.9.8 真机跑通过的 2772x1280 同一代码路径），
        // Rust 侧零 dpi 除法、cam.rs 零改动，坐标仍在唯一坐标系（backing）里。
        high_dpi: !cfg!(target_arch = "wasm32"),
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    // v1.9.10 wasm 陷阱可见化：越早装越好（后续任何 panic 都会回传 errlog）
    #[cfg(target_arch = "wasm32")]
    xx_dbg::install();
    // v1.5.0 GF_CLEAN：净版截图模式——删档保证从头开始（必须在读档之前）；
    // 无版本水印见 draw.rs version_mark
    // v1.8.0：GF_DEBUG 冒烟同样删档——冒烟会直置 npc_fav 等元数据并存档，
    // 若载入上次冒烟的存档，好感 ≥70 会在跑图途中误触好感事件模态，破坏确定性
    if std::env::var("GF_CLEAN").is_ok() || std::env::var("GF_DEBUG").is_ok() {
        let _ = std::fs::remove_file(save::PATH);
    }
    // v1.16.37 文案外置（textpack.bin，wasm）：字节经 index.html xx_text 插件回传，
    // 与 wasm/字体下载全并行预取（正常路径 exports 就绪时通常已就位）。装载顺序
    // 严格 textpack→font：ui.rs 字体解压失败的 expect 消息走 evtx(1824)，textpack
    // 先行装载才可达该路径文案；且 TEXT_BLOB 是 OnceLock——若任何 evtx/evf 调用
    // 抢在装载前触发惰性兜底（wasm 桩返 EMPTY）先占坑，init_text_from_bytes 的
    // set 永久失效、文案全空且不可覆写（红线：任何新的 evtx/evf 调用不得出现在
    // 本块之前）。失败码 96 与字体 95 相互独立（95 的 JS 分支文案是「字体未至」，
    // 96 走「文案未至，点击重试」；xx_state 处理器两分支并存）。-1=仍在下载、
    // -2=已失败（终态）、600 帧死线（~10s）——语义与字体轮询块同构，失败/死线 →
    // state(96) 且不进主循环；init_text_from_bytes 解压/UTF-8 校验失败同样返
    // false 走 state(96)——绝不静默落 EMPTY 继续跑（满屏空文案比黑屏更劣），
    // JS 侧加载层转失败文案 + 可点重试（绝不静默黑屏）。
    // v1.16.46 加载优化①（施工单三/勘察一提名①）：art::init_art() 自两轮询块
    // 之后上移至此（仅 wasm 路径，桌面保持原序见下方 cfg(not) 守卫）——boot 唯
    // 一既不依赖 textpack 也不依赖字体的 CPU 块（art.rs 运行时区零 evtx/evf/
    // TEXT_BLOB 引用，v11647_loadspeed_tests 静态钉看守；桌面路径零轮询直达
    // init_art 本身即证「无帧前提安全」，上方红线「evtx/evf 不得先于 textpack
    // 装载」不触）。上移后纹理生成与字体/textpack 网络等待重叠：正常路径
    // exports 就绪 0-1 帧命中收益≈0，慢网边沿收益数十至百余 ms（轮询
    // next_frame().await 期 CPU 空闲）。ART OnceLock 早 set 无副作用（art()
    // 消费点照旧，let _ = set 幂等）。
    #[cfg(target_arch = "wasm32")]
    art::init_art();
    #[cfg(target_arch = "wasm32")]
    {
        let mut waited = 0u32;
        let len = loop {
            let l = xx_text::len();
            // -2 是 JS 预取的终态失败（index.html xxTextFail 一次性置位、无重试
            // 回 0），立即 break 走 state(96) 失败收口。隐式契约与字体同款：
            // 若将来给 textpack 预取加重试逻辑（失败回 0），必须同步撤销本条件
            // ——重试窗口内 wasm 侧会误判终败。
            if l >= 0 || l == -2 || waited >= 600 {
                break l;
            }
            waited += 1;
            next_frame().await;
        };
        if len <= 0 {
            xx_dbg::state(96);
            return;
        }
        let mut buf = vec![0u8; len as usize];
        xx_text::read(&mut buf);
        if !data::init_text_from_bytes(&buf) {
            xx_dbg::state(96);
            return;
        }
    }
    // v1.16.10 字体外置（wasm）：字体 deflate 字节经 index.html xx_font 插件回传
    // （JS 与 wasm 下载全并行预取，exports 就绪时通常已就位——正常路径 0-1 帧命中，
    // 不把字体下载排到实例化之后串行）。-1=仍在下载、-2=已失败、N=就绪；600 帧
    // 死线（~10s）只防 wasm 侧无限空转，更长的 JS 侧慢载由 45s 看门狗/D1/D2 自动
    // 重载兜底。失败/死线 → state(95) 且不进主循环（场景码不发、加载层保持），
    // JS 侧显「资源加载失败（字体），点击重试」+可点重试——绝不静默黑屏。
    // v1.16.37 注：装载顺序 textpack（上块）先于本字体块（evtx(1824) 依赖），
    // 文案失败码 96 与字体 95 相互独立、互不影响。
    // 桌面端维持内嵌（ui.rs cfg 包住表本体本身，字节不进 wasm，构建产物零变化）。
    #[cfg(target_arch = "wasm32")]
    {
        let mut waited = 0u32;
        let len = loop {
            let l = xx_font::len();
            // v1.16.11 low 修复：-2 是 JS 预取的终态失败（index.html xxFontFail 一次性
            // 置位、无重试回 0），立即 break 走 state(95) 失败收口——旧逻辑只认 l>=0，
            // -2 时空转满 600 帧（60fps≈10s，真机帧泵差最长 ~30s 黑加载层）才报错。
            // 隐式契约：若将来给字体预取加重试逻辑（失败回 0），必须同步撤销本条件
            // ——重试窗口内 wasm 侧会误判终败。
            if l >= 0 || l == -2 || waited >= 600 {
                break l;
            }
            waited += 1;
            next_frame().await;
        };
        if len <= 0 {
            xx_dbg::state(95);
            return;
        }
        let mut buf = vec![0u8; len as usize];
        xx_font::read(&mut buf);
        ui::init_font_from_bytes(&buf);
    }
    #[cfg(not(target_arch = "wasm32"))]
    ui::init_font();
    // v1.16.23 减包刀②：事件臂文案资产化——boot 一次性 raw-deflate 解包
    // （数十 KB，miniz inflate <5ms，与字体同款通路；量级随收编增长，
    // 精确值勿写在注释里防漂——blob 实长见 pack_text.py 产出日志）。
    // v1.16.37 注：桌面仍走此内嵌解包路径零变化；wasm 侧 TEXT_BLOB 已由上方
    // xx_text 块的 init_text_from_bytes 先行 set，此处 get_or_init 直达已装
    // 快路径（幂等 no-op）。
    data::init_text();
    // v1.16.46 加载优化①：wasm 路径 init_art 已上移至 textpack 轮询块前（与网络
    // 等待重叠）——桌面无轮询块无收益，保持原序（init_text 之后）零改动
    #[cfg(not(target_arch = "wasm32"))]
    art::init_art();
    // v1.15.0 X5 排障：启动分段标记（st90 进入主体 / st91 空 Audio 就绪 /
    // st92 Game::new 就绪 / st93 进入主循环）。st 停在 90-93 = 启动死
    //（JS 侧看门狗据此自动重载）。
    #[cfg(target_arch = "wasm32")]
    xx_dbg::state(90);
    // v1.15.0 X5 启动死根治：音频不再阻塞启动（X5 内核 decodeAudioData
    // 在 suspended 态永不返回，详见 sounds.rs 注释）——协程后台解码，
    // 主循环每帧 take_ready 收货
    let audio = sounds::new_audio();
    // v1.15.2 H5 音频回放全量停用：真机 TapTap 实测（v1.15.1 双会话）主
    // future 于 ~30-40s 挂死（F144/112 冻结、frame() 照常返回），时间窗与
    // 「X5 慢速解码完成 → take_ready 收货 → start_bgm/play_sound 首跑」
    // 吻合；本地仿真（解码永挂→永不收货）与桌面（音频正常）均不死亡。
    // quad-snd 的 JS 音频出栈在该容器属不可控黑盒，整体移出关键路径：
    // wasm 不解码不回放（保活的近无声 JS 上下文是独立实现，照常工作），
    // 桌面版不受影响。若死亡档案显示停止回放后仍挂死，音频嫌疑解除。
    #[cfg(not(target_arch = "wasm32"))]
    sounds::start_async_load();
    #[cfg(target_arch = "wasm32")]
    xx_dbg::state(91);
    let mut g = Game::new(audio);
    #[cfg(target_arch = "wasm32")]
    xx_dbg::state(92);
    // v1.6.0 A 清晰度：high_dpi 后窗口按物理像素开窗，125%/150% 缩放下 screen_width()
    // 首帧只有 853/1024（物理/倍率）。这里请求 1280×720 逻辑尺寸（macroquad 内部 ×dpi →
    // 客户区 1920×1080 物理像素），第 2 帧起 screen_width()==1280、cam.rs fit==1 零改动、
    // 渲染分辨率=物理像素 → 文字锐利且窗口视觉尺寸与 v1.5.0 一致（100% 缩放时为 no-op）。
    // 回退方案 (a)：删掉本块即接受 853×480 逻辑视口（16:9 精确整除，fit=0.667 无断裂）。
    // 注意：request 至下一帧 next_frame().await 后才生效（macroquad window.rs 注释原文），
    // 150% 下首帧 ≈853 属预期，不算异常。
    #[cfg(not(target_arch = "wasm32"))]
    macroquad::window::request_new_screen_size(1280.0, 720.0);
    // v1.15.0：BGM 随懒加载收货时补开（此处 s 尚为 None，start_bgm 是 no-op）
    g.audio.sfx_on = g.meta.sfx;
    // v1.16.35 单1 刀1：GF_DEBUG 冒烟截图链桌面专属化——wasm 运行时永不可达
    //（env 恒 Err）却拖住 get_screen_data→glReadPixels import 与 export_png→
    // png encoder→flate2/miniz 压缩侧整条死链（基线 wasm 字节搜索实存：
    // 'shots/shot_' 1 命中、glReadPixels import 1 命中）。cfg 剪除后引用归零
    // 整链出 wasm；桌面冒烟链（smoke_desktop.py 依赖）原样保留。
    #[cfg(not(target_arch = "wasm32"))]
    let debug = std::env::var("GF_DEBUG").is_ok();
    #[cfg(not(target_arch = "wasm32"))]
    if debug {
        let _ = std::fs::create_dir_all("shots");
    }
    // shots 仅喂 autopilot（主循环内无其他消费点），随链同剪；frame 另被 wasm
    // 侧 xx_dbg HUD 心跳消费（main.rs alive/frame%8/HUD 行），保持无条件
    let mut frame = 0u32;
    #[cfg(not(target_arch = "wasm32"))]
    let mut shots = 0u32;
    #[cfg(target_arch = "wasm32")]
    xx_dbg::state(93);
    // v1.9.5 真机输入诊断（仅 wasm）：点击计数 + 最近点击的虚拟坐标常驻右上角。
    // 配合 JS 侧大号十字光标：一张真机截图即可区分"事件没到 Rust"（clicks 恒 0）
    // 与"到了但按钮判定不吃"（clicks 增长且十字在按钮上）。
    #[cfg(target_arch = "wasm32")]
    let (mut xx_clicks, mut xx_last): (u32, Option<(f32, f32)>) = (0, None);
    #[cfg(target_arch = "wasm32")]
    let mut xx_clicks_handled: u32 = 0;
    // v1.9.25 卡顿修复验收仪表（仅 wasm）：字体缓存 churn 计数上一帧采样值——
    // HUD 显示「总量/本帧增量」，banner 动画期应见 G:+0 U:+0（预热+字号离散化生效）
    #[cfg(target_arch = "wasm32")]
    let (mut xx_g_prev, mut xx_u_prev): (usize, usize) = (0, 0);
    // v1.9.12 菜单自动进入倒计时（仅 wasm）：真机"点按钮无效"的终极保险——
    // 倒计时归零直接 begin_mortal，零输入依赖；循环活着就必然进入，循环死了
    // 冻结的倒计时数字本身就是诊断（配合 JS 看门狗大旗分层定位）。
    // v1.15.4 智能闸：倒计时只在"输入桥疑似死"时催促（见菜单块注释）。
    #[cfg(target_arch = "wasm32")]
    let mut xx_auto: f32 = 8.0;
    // v1.15.4 菜单输入基线：菜单首帧快照 (JS 触达, Rust 已收)，倒计时闸只看
    // 菜单期增量——排除加载期的陈旧触摸（玩家等加载时点几下的欠账不该算数）
    #[cfg(target_arch = "wasm32")]
    let mut xx_menu_base: Option<(i32, u32)> = None;
    // v1.9.10 场景变化回传（wasm）：JS 侧 __xxState 断言"点按钮→进游戏"；
    // 0=Menu 1=Reality 2=Draft 3=Sim 4=Inherit 5=Settle 6=World
    #[cfg(target_arch = "wasm32")]
    let mut xx_scene_prev = Scene::World; // 与初始 Menu 不同，保证首帧上报 0
    loop {
        let dt = get_frame_time().min(1.0 / 20.0);
        // v1.15.0 音频懒加载收货：协程解码完成后并入，并按设置补开 BGM
        if g.audio.s.is_none() {
            if let Some(s) = sounds::take_ready() {
                g.audio.s = Some(s);
                if g.meta.music {
                    g.audio.start_bgm();
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if g.scene != xx_scene_prev {
            xx_scene_prev = g.scene;
            xx_dbg::state(match g.scene {
                Scene::Menu => 0,
                Scene::Reality => 1,
                Scene::Draft => 2,
                Scene::Sim => 3,
                Scene::Inherit => 4,
                Scene::Settle => 5,
                Scene::World => 6,
            });
        }
        // v1.6.0 B：开帧门闩清零（置位发生于上一帧绘制阶段、本帧输入/绘制前清零，时序闭合）
        g.sub_fresh = false;
        // v1.7.0：幻境广告倒计时按真实秒推进（与场景无关）
        g.tick_ad(dt);
        // 快捷键
        if g.scene == Scene::Sim {
            if is_key_pressed(KeyCode::Space) {
                g.speed = if g.speed == 0 { 2 } else { 0 };
            }
            if is_key_pressed(KeyCode::Key1) {
                g.speed = 1;
            }
            if is_key_pressed(KeyCode::Key2) {
                g.speed = 2;
            }
            if is_key_pressed(KeyCode::Key3) || is_key_pressed(KeyCode::Key4) {
                g.speed = 3;
            }
        }
        // v1.6.0 B：数字键场景无关转发（弹层热键；Sim 场景 submenu 恒 None → no-op）
        for (n, kc) in [(1usize, KeyCode::Key1), (2, KeyCode::Key2), (3, KeyCode::Key3)] {
            if is_key_pressed(kc) {
                crate::menu::sub_hotkey(&mut g, n);
            }
        }
        if is_key_pressed(KeyCode::Escape) {
            // v1.6.0 B：弹层优先关闭
            // v1.8.0 B4：好感事件卡独占期 Esc 被吞——事件必须抉择，不得绕开
            // v1.16.1：立绘鉴赏覆层最先关闭（模态独占，人物页/图鉴点立绘开启）
            // v1.16.11：手札回味覆层同批（图鉴已遇行点按开启，模态独占）
            if g.zoom_art.take().is_some() {
                g.play(crate::sounds::Which::Page);
            } else if g.ev_recall.take().is_some() {
                g.play(crate::sounds::Which::Page);
            } else if g.run_recall_open {
                // v1.16.13：终局页『本稿遭遇』列表（Scene::Inherit 专属会话态，
                // 回味覆层在其上层故先于本臂关闭）
                g.run_recall_open = false;
                g.play(crate::sounds::Which::Page);
            } else if g.rmodal.is_some() {
                // 吞掉：事件必须抉择
            } else if g.submenu.take().is_some() {
                g.play(crate::sounds::Which::Page);
            } else if g.panel != 0 {
                g.panel = 0;
                g.char_tab = 0; // 与角色面板 × 行为一致：关面板同时归零页签
                g.npc_scroll_reset(); // v1.10.2：人物页滚动会话态同批归零（先例 char_page 口径）
                // v1.8.0 B3/E3：关面板统一清各面板的挂起确认态（顺手修复既有缺陷：
                // Esc 关行囊后 sac_pending 残留，重开仍处确认态）
                g.sac_pending = None;
                g.buy_pending = None;
                g.refine_pending = None;
            } else if g.scene == Scene::World {
                crate::world::close_world(&mut g); // 远征中有卫语句拒绝离场
            }
        }
        if g.scene == Scene::Reality {
            // v1.6.0 B：弹层打开时 C/M 暂避让，防误触穿透
            // v1.8.0 B4：好感事件卡独占期一并避让
            // v1.10.2 复审②：离闭结算卡独占期同样避让（防卡上开面板/山河图穿透）
            // v1.12.1 复审③a：终卷演出页覆层独占期同样避让
            // v1.16.1 复审④：立绘鉴赏覆层独占期同样避让
            // v1.16.13 复审⑤：手札回味覆层独占期同样避让（守卫收敛为单口
            // key_overlay_blocking，main.rs 与单测共用；C 臂置 None 降级为纵深
            // 防御——守卫成立时恒 no-op，保留防后续新增覆层漏登记）
            if !g.key_overlay_blocking() {
                if is_key_pressed(KeyCode::C) {
                    // v1.16.11：C 键切面板不走 exec_panel_act（直接置 panel）
                    // v1.16.13 复审⑤：覆层态已由上方守卫整链避让（ev_recall 开启期
                    // 本臂不可达），置 None 降级为纵深防御——原「本口为四处清态的
                    // 最后一处」前提被守卫取代，保留防后续新增覆层漏登记
                    g.ev_recall = None;
                    g.panel = if g.panel == 5 { 0 } else { 5 };
                }
                if g.panel == 0 && is_key_pressed(KeyCode::M) {
                    crate::world::open_world(&mut g);
                }
            }
        }
        // 更新
        if g.scene == Scene::Sim {
            g.update_sim(dt);
        } else {
            g.time += dt;
            g.update_ambient(dt);
        }
        // v1.10.2 面板语料分帧预热（卡顿修复：面板首开 ≈ 温开）：菜单期每帧灌 ~40 字形
        if g.scene == Scene::Menu {
            ui::panel_warm_step(40);
        }
        // v1.9.25 周天吐纳：每帧 tick（内部自门控：仅 Reality 且弹层/事件/结算全关时累计）
        g.tick_auto(dt);
        // 绘制（v1.5.0：信箱相机，虚拟 1280×720；桌面恒等映射，H5 任意屏比例等比适配）
        set_camera(&crate::cam::view_cam());
        match g.scene {
            Scene::Menu => draw::draw_menu(&mut g, art::art()),
            Scene::Reality => draw::draw_reality(&mut g, art::art()),
            Scene::Draft => draw::draw_draft(&mut g, art::art()),
            Scene::Sim => draw::draw_sim(&mut g, art::art()),
            Scene::Inherit => draw::draw_inherit(&mut g, art::art()),
            Scene::Settle => draw::draw_settle(&mut g, art::art()),
            Scene::World => crate::world::draw_world(&mut g, art::art()),
        }
        // v1.9.3 触摸诊断（仅 wasm）：大号红色十字 = 游戏认为的指针位置（初始
        // 在左上角 0,0——若十字一直钉在角上，说明 Rust 从未收到指针移动）。
        // 右上角 clicks 计数 = Rust 实际收到的鼠标按下次数。
        #[cfg(target_arch = "wasm32")]
        {
            // v1.9.13 循环心跳：定期上报（JS 侧快速唤醒/看门狗/大旗的采样基础；
            // v1.9.13 真机实证：死亡后连续 frame() 叩击可唤醒循环（第 4 轮 +30 帧），
            // 上报越密，唤醒检测越快）。v1.9.16 粒度 15→8 帧：车夫 ~24fps 供血下
            // 上报间隔 ~0.33s，低帧率（触摸驱动 ~2fps）时也从 7.5s 缩到 4s——
            // 看门狗/大旗死线不再被上报粒度拖爆误判"心跳停滞"。
            if frame % 8 == 0 {
                xx_dbg::alive(frame as i32);
            }
            if is_mouse_button_pressed(MouseButton::Left) {
                xx_clicks += 1;
                xx_last = Some(crate::cam::mouse());
                xx_dbg::click(xx_clicks as i32);
            }
            // v1.9.23 调试开关：以下排障绘制默认关（?dbg=1 打开）
            if xx_dbg::debug_on() {
                let (mx, my) = crate::cam::mouse();
                draw_line(mx - 40.0, my, mx + 40.0, my, 3.0, Color::new(1.0, 0.1, 0.1, 0.9));
                draw_line(mx, my - 40.0, mx, my + 40.0, 3.0, Color::new(1.0, 0.1, 0.1, 0.9));
                draw_circle(mx, my, 4.0, Color::new(1.0, 0.1, 0.1, 1.0));
                draw_text(
                    &format!("{:.0},{:.0}", mx, my),
                    mx + 24.0,
                    my - 20.0,
                    24.0,
                    Color::new(1.0, 0.1, 0.1, 1.0),
                );
                let last_str = match xx_last {
                    Some((x, y)) => format!("{:.0},{:.0}", x, y),
                    None => "-".to_string(),
                };
                // 全链路诊断：D=wasm 缓存 dpi，S=wasm 屏幕尺寸，T=触摸数+原始位置，
                // M=mouse_position 原始值。dpr=1 制下应恒为 D:1.00 T/M=注入原值。
                let (mpx, mpy) = mouse_position();
                let ts = touches();
                let t_str = match ts.last() {
                    Some(t) => format!("{}@{:.0},{:.0}", ts.len(), t.position.x, t.position.y),
                    None => "0".to_string(),
                };
                draw_text(
                    &format!(
                        "c:{} F:{} l:{} D:{:.2} S:{:.0}x{:.0} T:{} M:{:.0},{:.0}",
                        xx_clicks,
                        frame,
                        last_str,
                        macroquad::miniquad::window::dpi_scale(),
                        screen_width(),
                        screen_height(),
                        t_str,
                        mpx,
                        mpy
                    ),
                    700.0,
                    40.0,
                    20.0,
                    Color::new(1.0, 0.9, 0.2, 1.0),
                );
                // v1.9.25 字体缓存 churn 仪表（第二行防溢出）：G=新字形栅格化 U=图集整图
                // texture_update 次数（总量/本帧增量）。验收口径：banner 弹出 0.6s 动画期
                // 逐帧增量 +0/+0（弹出前预热全档位 + pop 字号离散化后动画帧零缓存 miss）。
                // 临时计数逻辑（vendor text.rs/atlas.rs），真机验收通过后可整体移除。
                let gl = macroquad::text::GLYPH_RASTERS.load(std::sync::atomic::Ordering::Relaxed);
                let up = macroquad::text::ATLAS_UPLOADS.load(std::sync::atomic::Ordering::Relaxed);
                let (dg, du) = (gl - xx_g_prev, up - xx_u_prev);
                xx_g_prev = gl;
                xx_u_prev = up;
                draw_text(
                    &format!("G:{}/+{} U:{}/+{}", gl, dg, up, du),
                    700.0,
                    70.0,
                    20.0,
                    Color::new(0.7, 0.95, 1.0, 1.0),
                );
                // v1.15.0 X5 调度饥饿插桩：FrameFuture poll 总数/Pending 数——
                // 理论每主循环迭代 2 次 poll（1 Pending+1 Ready）；实测比即饥饿倍率
                let (ffp, fpd) = (
                    macroquad::FF_POLLS.load(std::sync::atomic::Ordering::Relaxed),
                    macroquad::FF_PENDS.load(std::sync::atomic::Ordering::Relaxed),
                );
                draw_text(
                    &format!("FF:{}/{}", ffp, fpd),
                    700.0,
                    94.0,
                    20.0,
                    Color::new(0.7, 0.95, 1.0, 1.0),
                );
                if let Some((x, y)) = xx_last {
                    draw_circle(x, y, 9.0, Color::new(1.0, 0.9, 0.2, 0.95));
                }
            }
            // v1.9.11 菜单兜底（真机"进去过一次、重进后点开始无效"的保险丝）：
            // 每个被消费的点击只评估一次——若落在「开始新的人生」矩形外扩 30 内
            // 而场景仍是 Menu（button() 因任何原因没吃到），强制 begin_mortal。
            // button() 正常触发时场景已离开 Menu，天然不会二次进入。
            if xx_clicks > xx_clicks_handled {
                xx_clicks_handled = xx_clicks;
                if g.scene == Scene::Menu {
                    if let Some((x, y)) = xx_last {
                        let (bx, by, bw, bh) = (320.0f32, 522.0f32, 300.0f32, 54.0f32);
                        let m = 30.0;
                        if x >= bx - m && x <= bx + bw + m && y >= by - m && y <= by + bh + m {
                            g.play(crate::sounds::Which::Click);
                            g.begin_mortal();
                        }
                    }
                }
            }
            // v1.9.12 菜单自检面板（v1.9.23 受调试开关控制，默认关）。
            // 同屏呈现 JS 视角（时钟心跳/触摸数）与 Rust 视角（已消费点击/帧数/
            // 场景）——真机 F 冻结 + fr 新鲜的"悖论"从此肉眼可判：
            //   触达涨/已收不涨 = 输入桥断（JS 看门狗同时会弹大旗+自动重载）；
            //   帧号/倒计时冻结  = 游戏循环死（时钟行仍跳 = JS 活着）；
            //   全部正常仍菜单  = 逻辑层（兜底与倒计时强制进入）。
            if g.scene == Scene::Menu {
                // v1.15.4 菜单输入基线（首帧快照）+ 智能闸判据
                if xx_menu_base.is_none() {
                    xx_menu_base = Some((xx_dbg::js_touches(), xx_clicks));
                }
                let bridge_dead = match xx_menu_base {
                    Some((t0, c0)) => xx_dbg::js_touches() - t0 > (xx_clicks - c0) as i32 + 2,
                    None => false,
                };
                if xx_dbg::debug_on() {
                    let fr = xx_dbg::js_fr();
                    let tch = xx_dbg::js_touches();
                    // 放右上角（黄色诊断行正下方），不遮标题/按钮/底部状态栏
                    draw_rectangle(
                        646.0,
                        84.0,
                        620.0,
                        96.0,
                        Color::new(0.0, 0.0, 0.0, 0.62),
                    );
                    draw_text(
                        // wasm 独立分支：evf 全限定（本文件无 data use）；异型实参逐位
                        // 显式 unsize（&[&dyn Display] 元素型一统，不吃推断顺序运气）
                        &crate::data::evf(1581, &[
                            &(tch) as &dyn core::fmt::Display,
                            &(xx_clicks) as &dyn core::fmt::Display,
                            &(frame) as &dyn core::fmt::Display,
                            &(fr) as &dyn core::fmt::Display,
                            &(g.scene_xx_name()) as &dyn core::fmt::Display,
                        ])/* 原文：自检 触达:{} 已收:{} 帧:{} 时钟:{}ms 场景:{} */,
                        662.0,
                        118.0,
                        20.0,
                        Color::new(0.5, 1.0, 0.7, 1.0),
                    );
                    let cd = if bridge_dead {
                        format!("{} 秒后自动进入", xx_auto.max(0.0) as i32)
                    } else {
                        crate::data::evtx(1802)/* 原文：等待点击（输入正常，不催促） */.to_string()
                    };
                    draw_text(
                        &crate::data::evf(1582, &[&(cd)])/* 原文：{} · 点「开始新的人生」立即开始 */,
                        662.0,
                        152.0,
                        20.0,
                        Color::new(1.0, 0.9, 0.4, 1.0),
                    );
                }
                // 倒计时（v1.15.4 智能闸）：只在输入桥疑似死时催促——菜单期内
                // JS 触达 > Rust 已收 + 2 = "玩家点了没反应"的实锤（v1.9.12
                // 保险的目标场景）。旧版真机帧泵坏（几 fps），dt 每帧钳 50ms
                // → 8 秒倒计时被拉长到分钟级，保险与体验无冲突；v1.15.3 帧泵
                // 修好后 8 秒首次以真实壁钟速度走完 → 观感"没有开始界面直接
                // 进游戏"。输入健康时安静等待，点按钮照常立即进入。
                // 任何途径离开菜单后本块不再执行，天然停摆。
                if bridge_dead {
                    xx_auto -= dt;
                    if xx_auto <= 0.0 {
                        g.play(crate::sounds::Which::Click);
                        // v1.10.2 前置修复（数据丢失）：有档恢复（含离线结算）而非无条件
                        // 开新人生——旧实现挂菜单 8 秒即被 begin_mortal 覆盖旧档人生；
                        // ?tap= 自动回归与 mumu 冒烟预期同步：有档时进的是 Reality
                        g.resume_or_begin();
                    }
                }
            }
        }
        set_default_camera();
        // 音效冲刷
        if let Some(w) = g.sfx_ok.take() {
            g.audio.play(w);
        }
        // v1.10.2 存档落盘去抖（卡顿修复·次要项②）：场景/弹窗/面板开合边界立即落，
        // 否则每 ≥10s 一落（v1.14.0 去抖窗 3.0→10.0：周天挂机 localStorage 写
        // 0.33→0.1 次/s；wasm 侧另有 index.html pagehide/visibilitychange 兜底，
        // native 关窗丢 ≤10s 属既定折中）
        g.save_timer += dt;
        let sig = (
            g.scene as u8,
            g.panel,
            g.rmodal.is_some(),
            g.modal.is_some(),
            g.submenu.is_some(),
            g.world.shop,
            g.world.dev,
            g.world.exp.is_some(),
        );
        if sig != g.prev_sig {
            g.save_flush();
        } else if g.save_dirty && g.save_timer >= 10.0 {
            g.save_flush();
        }
        g.prev_sig = sig;
        // v1.14.0 立绘焕新时刻：金环闪光计时递减（会话态，render_left 收敛闪光用）
        if g.tier_flash > 0.0 {
            g.tier_flash = (g.tier_flash - dt).max(0.0);
        }
        // 剧情演出包：卡面/终局页入场动效计时递减（会话态，draw_modal_card/
        // draw_ending_page 相位反推消费）。挂主循环而非 update_sim——modal 开启期
        // update_sim 冻结（收起暂避期间计时照走，重开卡面不二次闪动），照 tier_flash 先例
        if g.modal_anim > 0.0 {
            g.modal_anim = (g.modal_anim - dt).max(0.0);
        }
        if g.ending_anim > 0.0 {
            g.ending_anim = (g.ending_anim - dt).max(0.0);
        }
        // 剧情演出包⑫ 天气过渡氛围层计时递减（会话态，draw_weather_veil 三角包络
        // 消费），照 modal_anim 主循环先例——modal 开启期 update_sim 冻结，触发口
        //（推岁）在冻结期不会发生，无同帧竞争
        if g.weather_anim > 0.0 {
            g.weather_anim = (g.weather_anim - dt).max(0.0);
        }
        // 演出包㉑ 宿敌斩杀·血芒四沿计时递减（会话态，draw_banner 红边四沿共用
        // brk_veil_a 三角包络消费），照 weather_anim 主循环先例——1.2s 一次性自灭
        if g.neme_veil > 0.0 {
            g.neme_veil = (g.neme_veil - dt).max(0.0);
        }
        // 演出包㉒ 周天吐纳·气脉呼吸计时递减（会话态，render_left 修为条 halo 共用
        // 包络消费），照 weather_anim 主循环先例——act_cultivate 每载重置=持续吐纳
        // 时呼吸不灭，停手/auto 停后 1.6s 内收敛 0
        if g.qi_breath > 0.0 {
            g.qi_breath = (g.qi_breath - dt).max(0.0);
        }
        // 演出包㉓ 天赍落笔·镜纹荡漾计时递减（会话态，draw_draft 卡片区金纹环 +
        // draw_sim 首段金环共用包络消费），照 qi_breath 主循环先例——0.9s 一次性
        // 自灭（回镜页再入时若仍有残窗由 draw_draft 兜底口消费）
        if g.draft_pact > 0.0 {
            g.draft_pact = (g.draft_pact - dt).max(0.0);
        }
        // 演出包㉔ 遗泽拾取·魂光拾遗计时递减（会话态，draw_inherit 此生卡金辉
        // 描边共用包络消费），照 qi_breath 主循环先例——1.0s 一次性自灭；覆层
        // 独占分支早退不消费不破稳态（重新可见时包络自然衰减）
        if g.inh_spark > 0.0 {
            g.inh_spark = (g.inh_spark - dt).max(0.0);
        }
        // 剧情演出包⑬ 鉴赏覆层入画计时递减（会话态，draw_zoom_overlay 相位反推
        // 消费），照 weather_anim 主循环先例——覆层为模态独占屏（下层不绘），0.22s
        // 一次性自灭，开启期任意点按即关（命中所见，无同帧竞争）
        if g.zoom_anim > 0.0 {
            g.zoom_anim = (g.zoom_anim - dt).max(0.0);
        }
        // 演出包⑰-2 底栏九钮 stagger 计时递减（会话态，draw_reality 底栏九钮相位
        // α 消费），照 zoom_anim 主循环先例——稳态 anim==0 时各钮 clamp 收敛 1.0
        // 逐像素恒等（零成本快路径），0.27s 窗内逐钮错峰显影
        if g.bar_anim > 0.0 {
            g.bar_anim = (g.bar_anim - dt).max(0.0);
        }
        // 演出包㉕ 坊市成交·金铃涟漪计时递减（会话态，draw_shop 丹药阁六行下划
        // 线错峰显影共用包络消费），照 qi_breath 主循环先例——0.9s 一次性自灭
        if g.market_ping > 0.0 {
            g.market_ping = (g.market_ping - dt).max(0.0);
        }
        // 演出包㊱ 坊市藏经阁购得·金光符纸计时递减（会话态，draw_shop 藏经阁
        // 当前修习行盒缘脉冲共用包络消费），照 market_ping 主循环先例——0.9s
        // 一次性自灭
        if g.tech_ping > 0.0 {
            g.tech_ping = (g.tech_ping - dt).max(0.0);
        }
        // 演出包㊳ 坊市页签切换微动效计时递减（会话态，draw_shop 选中页签下划
        // 线横扫亮带共用包络消费），照 tech_ping 主循环先例——0.35s 一次性自灭
        if g.shop_ping > 0.0 {
            g.shop_ping = (g.shop_ping - dt).max(0.0);
        }
        // 演出包㉖ 远征启程·霞光启幡计时递减（会话态，draw_world 地图画布霞光
        // 横线竖扫共用包络消费），照 qi_breath 主循环先例——1.2s 一次性自灭
        if g.exp_depart > 0.0 {
            g.exp_depart = (g.exp_depart - dt).max(0.0);
        }
        // 演出包㉗ 远征收手·霞光合拢计时递减（会话态，draw_world 地图画布霞光
        // 横线自下而上竖扫共用包络消费），照 exp_depart 主循环先例——1.0s 一次
        // 性自灭；exp_quit 经 sync_save 落档但演出为会话态不进存档
        if g.exp_return > 0.0 {
            g.exp_return = (g.exp_return - dt).max(0.0);
        }
        // 演出包㉘ 离闭归来·结算卡浮现计时递减（会话态，draw_offline_card 暗幕
        // α 淡入相位反推消费），照 zoom_anim 主循环先例——0.22s 一次性自灭；
        // 稳态 anim==0 → 暗幕 α 恒等 0.78 逐像素不变
        if g.offline_anim > 0.0 {
            g.offline_anim = (g.offline_anim - dt).max(0.0);
        }
        // 演出包㉚ 现实突破·钟磬光纹计时递减（会话态，draw_reality 主区钟磬光纹
        // 共用包络消费），照 exp_return 主循环先例——1.0s 一次性自灭；三 ok 臂
        // 置值、败臂不置（game.rs act_break 三口），稳态 bell==0 早退零像素
        if g.brk_bell > 0.0 {
            g.brk_bell = (g.brk_bell - dt).max(0.0);
        }
        // 演出包㉜ 山河图·节点抵达踏痕计时递减（会话态，draw_world 玩家标记块
        // 旁两环外扩踏痕共用包络消费），照㉚ 主循环先例——0.9s 一次性自灭；
        // travel 唯一抵达口置值、死亡臂/出生口不置，稳态 arrive_t<=0 早退零像素
        if g.arrive_t > 0.0 {
            g.arrive_t = (g.arrive_t - dt).max(0.0);
        }
        // 演出包㉝ 现实冲击失败·墨痕褪散计时递减（会话态，draw_reality 败臂内收
        // 环+轻暗罩共用包络消费），照㉚ 主循环先例——1.0s 一次性自灭；三败臂
        // 置值、ok 臂不置（game.rs act_break 三口），稳态 fail==0 早退零像素
        if g.brk_fail_t > 0.0 {
            g.brk_fail_t = (g.brk_fail_t - dt).max(0.0);
        }
        // 演出包㉞ 草稿退回·道韵入账流光计时递减（会话态，draw_inherit 道韵行
        // 亮带横扫共用包络消费），照㉜ 主循环先例——0.9s 一次性自灭；sim_die
        // 尾段唯一置值口，稳态 arrive<=0 早退零像素
        if g.inh_arrive_t > 0.0 {
            g.inh_arrive_t = (g.inh_arrive_t - dt).max(0.0);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if debug {
            autopilot(&mut g, frame, &mut shots);
        }
        // 自增无条件：wasm HUD 心跳（alive/frame%8）消费 frame 值；
        // 赋值表达式语句挂 #[cfg] 属 E0658 实验特性，勿挂
        frame += 1;
        next_frame().await
    }
}

// 自动驾驶：自动玩几个轮回并截图，用于无人冒烟验收
// v1.16.0：截图门与退出阈值 63→67（新增道途一念扩镜 063/064）
// v1.16.35 单1 刀1：wasm 剪除——链上 get_screen_data→miniquad read_pixels→
// glReadPixels import 与 export_png→image::save_buffer→png encoder→flate2
// ZlibEncoder→miniz_oxide 压缩侧整条为桌面冒烟独占（vendor lib.rs:429 的
// 第二处 get_screen_data 在 #[cfg(one_screenshot)] 内，feature 未开）；
// 桌面侧代码零改动，冒烟链照旧。
#[cfg(not(target_arch = "wasm32"))]
fn autopilot(g: &mut Game, frame: u32, shots: &mut u32) {
    if frame % 120 == 30 && *shots < 76 {
        let img = get_screen_data();
        let path = format!("shots/shot_{:03}.png", *shots);
        img.export_png(&path);
        *shots += 1;
        if *shots >= 76 {
            // v1.10.2：落盘去抖后 sync_save 只置脏，退出前必须显式 flush
            g.save_flush();
            std::process::exit(0);
        }
    }
    // 面板巡检：shots 24..32 依次 坊市(丹药阁)/坊市(点数兑换)/坊市(藏经阁)/行囊(丹药)/
    // 行囊(法宝·补贴装备)/主界面+修炼弹层/人物页(好感度)/主界面
    // （v1.6.0：B 三页签坊市与行囊、Cult 弹层、D 人物页入镜；
    //   冒烟直置 submenu 不经 open_sub 门闩——冒烟无鼠标同帧点击，
    //   且门闩由主循环开头清零，不影响 shot_029 之后的帧）
    if *shots >= 24 && *shots < 32 && g.scene == Scene::Reality {
        let seq = [1usize, 1, 1, 2, 2, 0, 5, 0];
        g.panel = seq[(*shots - 24) as usize] as u8;
        g.shop_tab = match *shots {
            24 => 0,
            25 => 2,
            26 => 1,
            _ => g.shop_tab,
        };
        g.bag_tab = match *shots {
            27 => 0,
            28 => 1,
            _ => g.bag_tab,
        };
        g.char_tab = match *shots {
            30 => 3, // 角色·人物页（好感度三卡）
            _ => 0,
        };
        // 冒烟专用：人物页入镜前给现实主角注入道侣（正式玩法不由此入账；
        // 覆盖 v1.7.1 道侣 AI 立绘 comp_ovr 渲染路径——有 comp_N.png 即见其像，无则丹药图标）
        if *shots == 30 && frame % 120 == 0 {
            if let Some(l) = g.life.as_mut() {
                l.companion = Some("闻人未晚".to_string());
                l.comp_fav = 60;
            }
        }
        if *shots != 29 {
            g.submenu = None;
        }
        // 冒烟专用：发放两件法宝并演示装备（正式玩法不由此入账；equip_relic 自守卫）
        if *shots == 28 && frame % 120 == 0 {
            if let Some(l) = g.life.as_mut() {
                if !l.relics.contains(&0) {
                    l.relics.push(0);
                }
                if !l.relics.contains(&1) {
                    l.relics.push(1);
                }
            }
            g.equip_relic(0);
        }
        // 修炼弹层入镜（shot_029：闭关苦修/冲击破境/返回）
        if *shots == 29 {
            g.submenu = Some(crate::menu::Sub::Cult);
        }
        // 冒烟专用（GF_DEBUG）：剧情演出包⑪⑫ 演出帧入镜（正式玩法不由此入账，照上方
        // 道侣/法宝注入先例）——勘察风险3：shots 目检口径新增「banner 流光帧/天气过渡
        // 帧」两类动画帧，注入使其每轮冒烟可复认。触发帧错开截图帧（%120==90，截图在
        // %120==30），下次截图恰落动画中期：横幅龄 1.0s（t=1.4→k≈0.42 流光中带、a=1、
        // pop 收敛完）；weather_anim=1.4−1.0s≈0.4（k=0.5 三角包络峰值 α=表值/255）。
        // 各只活一个截图窗：横幅 2.4s 自灭于下下张截图前，veil 0.4s 包络余量同此
        if *shots == 27 && frame % 120 == 90 {
            // 文本走生产同款格式（game.rs:3492 模式）取 REALMS 表名——横幅文本
            // 逐字必须已在字库（font_cover_scan 红线），禁写表外词（曾试「筑基境」
            // 即字库外字「筑」渲染跳字，已纠正）
            g.show_banner(
                format!("突破 · {}境", crate::data::REALMS[2].name),
                crate::game::C_GOLD,
            );
        }
        if *shots == 30 && frame % 120 == 90 {
            if let Some(l) = g.life.as_mut() {
                l.weather = 2; // 雨：WEATHER_TINT[2] 表值 α=34，保证非晴可画
            }
            g.weather_anim = 1.4; // 冒烟注入超设计上限（正式路径恒 ≤0.8），只为截图对准包络峰
        }
        return;
    }
    if frame < 30 {
        return;
    }
    // v1.7.0 死档→广告→献祭链路（51..54 置场，对应截图 052..055；frame%120 错开截图帧）
    // v1.8.0：链路后追加扩镜 56..59（056 行囊炼化 / 057 人物页四卡 / 058 区域图鉴 / 059 帮助页签）
    if *shots >= 51 && *shots <= 54 {
        if frame % 120 == 0 {
            match *shots {
                // 强制死档场：回现实、清点数/灵石/法宝 → shot_052 底栏「山穷水尽」
                51 => {
                    g.scene = Scene::Reality;
                    g.sim = None;
                    g.draft.clear();
                    g.picked.clear();
                    g.panel = 0;
                    g.submenu = None;
                    g.meta.sim_points = 0;
                    if let Some(l) = g.life.as_mut() {
                        l.stones = 0;
                        l.relics.clear();
                        l.equipped.clear();
                    }
                }
                // shot_052 已拍 → 打开广告浮层 → shot_053
                52 => g.start_ad(),
                // shot_053 已拍 → 倒计时快进到可领取 → shot_054
                53 => g.ad = Some(0.0),
                // shot_054 已拍 → 领取，再发一件法宝献祭 → shot_055
                54 => {
                    g.collect_ad();
                    if let Some(l) = g.life.as_mut() {
                        if !l.relics.contains(&5) {
                            l.relics.push(5);
                        }
                    }
                    g.sacrifice_relic(5);
                }
                _ => {}
            }
        }
        return;
    }
    // v1.8.0 百炼乾坤扩镜（56..62 置场，对应截图 056..062；frame%120 单发，同死档链范式）
    // （R1 验收补镜：060 轮回烙印页签 / 061 藏经阁求购确认态 / 062 好感事件卡 rmodal；
    //   B4 键盘守卫链截图法不可验，保持静态代码审查口径）
    if *shots >= 56 && *shots <= 62 {
        if frame % 120 == 0 {
            match *shots {
                // 56：行囊法宝页+炼化选材态——relic_lv[0]=2 徽标入镜、row0 取消炼化 / row1 选为材料
                56 => {
                    g.scene = Scene::Reality;
                    g.sim = None;
                    g.modal = None; // 清模拟尾段可能残留的事件卡（draw_modal_card 双通道保险）
                    g.rmodal = None;
                    g.rmodal_npc = None;
                    g.panel = 2;
                    g.bag_tab = 1;
                    g.submenu = None;
                    if let Some(l) = g.life.as_mut() {
                        if !l.relics.contains(&0) {
                            l.relics.push(0);
                        }
                        if !l.relics.contains(&1) {
                            l.relics.push(1);
                        }
                        l.relic_lv[0] = 2; // 冒烟专用：灵纹等级徽标（正式玩法不由此入账）
                    }
                    g.refine_pending = Some(0);
                }
                // 57：人物页四卡（npc_fav 直置不经 add_fav——不触发 rmodal 好感事件）
                57 => {
                    g.panel = 5;
                    g.char_tab = 3;
                    g.submenu = None;
                    g.refine_pending = None;
                    g.meta.npc_fav = [72, 45, 80, 20];
                }
                // 58：山河图志+区域图鉴弹层（顶栏机制短标一并入镜）
                58 => {
                    g.panel = 0;
                    g.char_tab = 0;
                    crate::world::open_world(g);
                    crate::menu::open_sub(g, crate::menu::Sub::Atlas);
                }
                // 59：帮助面板·操作·技巧页签（清掉 58 遗留的图鉴弹层——冒烟直置不经 Esc 链）
                59 => {
                    g.submenu = None;
                    crate::world::close_world(g);
                    g.panel = 4;
                    g.help_tab = 1;
                }
                // 60（R1 补镜）：轮回烙印第 2 页签「机缘·造化」（B1 行带 5..9 入镜）
                60 => {
                    g.panel = 3;
                    g.tab = 1;
                    g.play(crate::sounds::Which::Page);
                }
                // 61（R1 补镜）：坊市藏经阁 + 求购二次确认态（B3「确认求购?」150px 钮入镜）
                61 => {
                    g.panel = 1;
                    g.shop_tab = 1;
                    g.buy_pending = Some(1); // 冒烟直置确认态（正式玩法由求购钮置位）
                }
                // 62（R1 补镜）：现实侧好感事件卡（D2 rmodal 模态通道入镜；直置不经 add_fav）
                62 => {
                    g.panel = 0;
                    g.buy_pending = None;
                    g.meta.npc_fav[crate::npc::NPC_SENIOR] = 80; // 与卡面归属一致（不触发 add_fav 链）
                    if let Some(card) = crate::npc::npc_event_card(crate::npc::NPC_SENIOR) {
                        g.rmodal = Some(card);
                        g.rmodal_npc = Some(crate::npc::NPC_SENIOR);
                    }
                }
                _ => {}
            }
        }
        return;
    }
    // v1.16.0 道途一念扩镜（63..64 置场，对应截图 063..064；frame%120 单发，同 56..62 范式）
    // v1.16.0 交游图鉴扩镜（65..66 置场，对应截图 065..066——与指引共用同一序列、编号统一）
    if *shots >= 63 && *shots <= 66 {
        if frame % 120 == 0 {
            match *shots {
                // 63：现实主界面指引带——清 62 镜遗留 rmodal/rmodal_npc，置 P=1
                // 『开模拟』叶入镜；qi=0/清宿敌防破境/寻仇叶截胡（冒烟专用直置，
                // 正式玩法不由此入账）
                63 => {
                    g.rmodal = None;
                    g.rmodal_npc = None;
                    g.scene = Scene::Reality;
                    g.sim = None;
                    g.panel = 0;
                    g.submenu = None;
                    g.meta.sim_points = 1;
                    g.meta.neme = None;
                    if let Some(l) = g.life.as_mut() {
                        l.qi = 0.0;
                        // 评审修复（guide#6 确定性）：钉死叶 4 前置——loc 移出洞府后
                        // 洞府扩建叶被 loc 门压制，自动驾驶到本帧无论 stones/contrib
                        // 处于何值，指引带必落『开模拟』（叶 7）
                        l.loc = crate::data::NODE_MARKET;
                    }
                }
                // 64：跳转执行器实走——置 P=0/S=3000（叶 8）后调 exec_jump(Shop)，
                // 画面应落坊市·点数兑换（与既有入口逐帧等价的实机验证）
                64 => {
                    g.rmodal = None;
                    g.rmodal_npc = None;
                    g.scene = Scene::Reality;
                    g.sim = None;
                    g.panel = 0;
                    g.submenu = None;
                    g.meta.sim_points = 0;
                    if let Some(l) = g.life.as_mut() {
                        l.stones = 3000;
                        l.qi = 0.0;
                    }
                    g.meta.neme = None;
                    crate::guide::exec_jump(g, crate::guide::GuideAct::Shop);
                }
                // 65（交游图鉴）：panel=5+char_tab=4+注入 comp_bonds[0]=1+道侣闻人未晚
                // +comp_fav=60（照 shot_030 道侣注入范式；正式玩法不由此入账）——
                // 图鉴首屏（卡 0 真名/真立绘/情谊条 + 9 张未识卡）入镜
                65 => {
                    g.rmodal = None;
                    g.rmodal_npc = None;
                    g.scene = Scene::Reality;
                    g.sim = None;
                    g.panel = 5;
                    g.char_tab = 4;
                    g.submenu = None;
                    g.meta.comp_bonds[0] = 1;
                    if let Some(l) = g.life.as_mut() {
                        l.companion = Some("闻人未晚".to_string());
                        l.comp_fav = 60;
                    }
                    g.npc_scroll = 0.0; // 图鉴首屏（照 shot_030 注入后回默认视位）
                }
                // 66（交游图鉴）：置图鉴滚动 max（2588）——列表尾段 NPC 卡+页脚进度入镜
                66 => {
                    g.npc_scroll = 2588.0;
                }
                _ => {}
            }
        }
        return;
    }
    // v1.16.41 演出包⑬⑭扩镜（67..69 置场，对应截图 067..069；勘察风险 8 目检锚：
    // 鉴赏覆层入画动画 + 横幅落定震颤）。⑬两帧错开截图帧（截图在 %120==30）：
    // 067 注入于 %120==24（截图前 6 帧≈0.1s → anim≈0.12，p≈0.45 入画中期——大图
    // 半透+暗幕减淡+沉降+文字未满 α）；068 注入于 %120==0（截图前 30 帧≈0.5s >
    // 0.22s 自灭 → p=1.0 稳态帧，与旧实现逐像素一致口径的实机取证）。069 横幅注入
    // 于 %120==117（截图前 33 帧≈0.55s → banner 龄 0.55s：k≈0.229 落定震颤活跃域
    // 中段、pop 已收敛 a=1；±1.2px 位移由 banner_sweep_tests 钉测保证，截图证渲染
    // 无扰）。人物注入照 shot_030 范式（正式玩法不由此入账）
    if *shots >= 67 && *shots <= 70 {
        if *shots == 67 && frame % 120 == 24 {
            g.scene = Scene::Reality;
            g.panel = 5;
            g.char_tab = 3;
            let z = crate::game::ZoomArt::Npc(0);
            crate::charpanel::prewarm_zoom_text(g, &z);
            g.zoom_art = Some(z);
            g.zoom_anim = 0.22;
        }
        if *shots == 68 && frame % 120 == 0 {
            g.scene = Scene::Reality;
            g.panel = 5;
            g.char_tab = 3;
            let z = crate::game::ZoomArt::Npc(0);
            crate::charpanel::prewarm_zoom_text(g, &z);
            g.zoom_art = Some(z);
            g.zoom_anim = 0.22;
        }
        if *shots == 69 && frame % 120 == 117 {
            g.scene = Scene::Reality;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.show_banner(
                format!("突破 · {}境", crate::data::REALMS[2].name),
                crate::game::C_GOLD,
            );
        }
        // v1.16.42 勘察二主选 A 扩镜（070 门中差事上品档）：指引面板第三签+钳表行 0
        //+done=4（comm_premium 节律第 5 条=上品）——徽标「上品 · 报酬翻倍」金标+进度
        // 行同帧入镜（照 24..32 面板巡检注入范式，正式玩法不由此入账）
        if *shots == 70 && frame % 120 == 0 {
            g.scene = Scene::Reality;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.panel = 6;
            g.guide_tab = 2;
            g.meta.comm_sel = 0;
            g.meta.comm_prog = 1; // 未达标态：进度行 1/2 入镜
            g.meta.comm_done = 4; // 上品档：徽标入镜
            crate::draw::prewarm_guide_panel(g);
        }
        return;
    }
    // 剧情演出包⑯⑮+委托称号目检扩镜（照 027/067/069 注入先例，正式玩法不由此
    // 入账）：071=横幅逐字窗中段帧（注入 frame%120==26 拍点前 4 帧，k≈0.03 字距
    // 展开中）；072=鉴赏覆层动画中期帧（注入 %120==29 直写 zoom_anim=0.127，拍帧
    // p≈0.42 沉降+轻摆起振段（轻摆峰值在 p≈0.141，见 zoom_breath_dx 注——上轮
    // low③ 口径改准）；覆层模态独占早退无残影）；073=成就·称号页
    // panel=5+char_tab=2+comm_done=10——格 19『差事十全』earned 金边态入镜（右栏
    // 20 格版式 row6 col1 x=880 y=570 底 630<页脚）。三块包 return 块（照 67..=70
    // 款）：隔断本函数下方镜头编排的「panel!=0 且 frame%60==0 强关面板」分支——
    // 073 拍点距注入若 ≥60 帧会被强关（首跑实测踩中改 return 化）；073 注入帧
    // 同帧清 banner/zoom 残余保称号页纯净入镜。
    if *shots >= 71 && *shots <= 73 {
        if *shots == 71 && frame % 120 == 26 {
            // 清 070 第三签残留（return 化后面板状态跨 shot 延续）——横幅主界面
            // 纯净入镜（照 069 块 zoom/anim 清场先例）
            g.rmodal = None;
            g.scene = Scene::Reality;
            g.panel = 0;
            g.submenu = None;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.show_banner(
                format!("突破 · {}境", crate::data::REALMS[2].name),
                crate::game::C_GOLD,
            );
        }
        if *shots == 72 && frame % 120 == 29 {
            g.scene = Scene::Reality;
            g.panel = 5;
            g.char_tab = 3;
            let z = crate::game::ZoomArt::Npc(0);
            crate::charpanel::prewarm_zoom_text(g, &z);
            g.zoom_art = Some(z);
            g.zoom_anim = 0.127;
        }
        if *shots == 73 && frame % 120 == 0 {
            g.rmodal = None;
            g.scene = Scene::Reality;
            g.panel = 5;
            g.char_tab = 2;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.banner = None;
            g.meta.comm_done = 10;
            crate::charpanel::prewarm_title_page();
        }
        return;
    }
    // 演出包⑰ 目检扩镜（照 071-073 return 化先例，正式玩法不由此入账）：
    // 074=底栏九钮 stagger 中期帧（注入 %120==26 直写 bar_anim 余值≈T×0.7，
    // 拍点 30 前递减 4 帧 dt≈0.067s → e≈0.15 前 4 钮显影/槽 4 半透/槽 5..8 未起
    // 错峰入镜）；075=stagger 稳态对照帧（bar_anim=0 恒等基线——底栏全显影
    // 逐像素=旧实现的目检自证）。两块包 return 化同 071-073 款隔断强关分支。
    if *shots >= 74 && *shots <= 75 {
        if *shots == 74 && frame % 120 == 26 {
            g.rmodal = None;
            g.scene = Scene::Reality;
            g.panel = 0;
            g.submenu = None;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.banner = None;
            g.bar_anim = crate::game::BAR_ANIM_T * 0.7;
        }
        if *shots == 75 && frame % 120 == 26 {
            g.rmodal = None;
            g.scene = Scene::Reality;
            g.panel = 0;
            g.submenu = None;
            g.zoom_art = None;
            g.zoom_anim = 0.0;
            g.banner = None;
            g.bar_anim = 0.0;
        }
        return;
    }
    match g.scene {
        Scene::Menu => {
            if frame % 30 == 0 {
                g.begin_mortal();
            }
        }
        Scene::Reality => {
            // v1.6.0 镜头：32 开地图（World 分支 33 起覆盖山河弹层/洞府/远征）
            if *shots == 32 && frame % 30 == 0 {
                crate::world::open_world(g);
                return;
            }
            // v1.6.0 C：强制寻仇胜利 → spawn_next_neme→advance_map 换幕链（横幅入镜）
            if *shots == 46 && frame % 120 == 0 {
                g.debug_win_revenge();
                return;
            }
            // v1.6.0 C：换幕后重开地图（西漠），选点天雷峰终帧
            if *shots == 47 && frame % 30 == 0 {
                crate::world::open_world(g);
                g.world.sel = crate::data::NODE_PEAK;
                return;
            }
            // v1.6.0 补镜头（验收第 1 轮发现③）：48 归返现实后强开一次模拟，
            // 由 Draft/Sim 分支接力为事件弹窗与继承画面补确定性入镜（48..51）
            if *shots == 48 && frame % 30 == 0 {
                if g.meta.sim_points >= g.sim_cost() {
                    g.start_draft();
                }
                return;
            }
            if g.panel != 0 {
                if frame % 60 == 0 {
                    g.panel = 0;
                }
                return;
            }
            // 46 起留给强制斩敌换幕镜头，不再消耗现实岁月
            if frame % 45 == 0 && *shots < 44 {
                if g.meta.sim_points >= g.sim_cost() {
                    g.start_draft();
                } else if g.can_break() {
                    g.act_break();
                } else {
                    g.act_cultivate(false); // 冒烟手点口径：全量日志+音效
                }
            }
        }
        Scene::Draft => {
            let wait = if *shots < 3 { 130 } else { 30 };
            if frame % wait == 0 {
                if g.picked.is_empty() {
                    g.toggle_pick(0);
                } else {
                    g.launch_sim();
                }
            }
        }
        Scene::Sim => {
            // 前几张截图用慢速看播放效果，之后跳过；48..51 尾段强制慢速供弹层入镜
            g.speed = if *shots < 3 || (*shots >= 48 && *shots < 51) {
                1
            } else {
                3
            };
            // 尾段确定性弹层（验收第 1 轮发现③）：速 3 下弹窗同帧自选不渲染、
            // 自然事件又依赖 RNG，48 镜从未捕获新弹窗布局。这里注入真实 EventCard
            // 走真实 draw_sim 渲染路径（纵排大按钮 + eff_desc 副标）；
            // 若自然事件已先弹出（is_none 守卫）则顺带入镜。慢速下弹窗冻结画面。
            if *shots >= 49 && *shots < 51 && g.modal.is_none() && g.sim.is_some() {
                let mut card = game::EventCard {
                    kind: game::CardKind::Npc,
                    actor: None, // 仙人问道无人物立绘，维持原版式
                    rare: false,
                    stage: None,
                    cat: None,
                    scene: None,
                    brk: false,
                    title: "仙人问道".into(),
                    text: crate::data::evtx(36)/* 原文：云端降下一位白须仙人，含笑看你：「小子，老夫可指你一条路，要哪般？」 */
                        .into(),
                    opts: Vec::new(),
                };
                let mut e1 = game::Eff::new();
                e1.dao = 8.0;
                e1.qi_pct = 0.15;
                e1.msg = vec!["道心+8，修为+15%".into()];
                card.opts.push(("求道！".into(), e1));
                let mut e2 = game::Eff::new();
                e2.special = 8;
                e2.good = false;
                e2.msg = vec!["你求问武道。战力永久+12%！".into()];
                card.opts.push(("求武！".into(), e2));
                let mut e3 = game::Eff::new();
                e3.life_y = 50.0;
                e3.msg = vec!["你求问长生。寿元+50 载".into()];
                card.opts.push(("求寿！".into(), e3));
                g.modal = Some(card);
            }
            // 末窗强制落幕：保证继承画面被 shot_051 捕获（弹层开着也会被一并清掉；
            // 继承画面此后被 Inherit 分支冻结，稳定撑到截图帧）
            if *shots == 51 && frame % 120 == 0 && g.sim.is_some() {
                g.sim_die(crate::data::evtx(1803)/* 原文：冒烟验证：一世至此落幕，镜中造化待你选取。 */);
            }
        }
        Scene::Inherit => {
            // 48 起尾段冻结：sim_die 后继承画面保持静止，稳定撑到 shot_051；
            // 继承选项交互已在 0..47 流程每世覆盖，此处不再动作
            if *shots >= 48 {
                return;
            }
            if frame % 40 == 0 {
                if g.inherit_picked < g.inherit_max() && !g.inherit_opts.is_empty() {
                    g.take_inherit(0);
                } else {
                    g.finish_inherit();
                }
            }
        }
        Scene::Settle => {
            if frame % 120 == 0 {
                g.settle = None;
                g.begin_mortal();
            }
        }
        Scene::World => {
            // v1.6.0 镜头（33 起步）：33 地图全景｜34 选中荒骨战场+山河弹层（前往确认，%120 单发）
            // 35 弹层取消→travel 前往青云宗（sel 同步归位防高亮残留）｜36 拜入+宗门任务（长老好感）
            // 37 赶路清源洞府｜38 冒烟补贴+开洞府经营｜39 升聚灵阵｜40 升灵田
            // 41 收经营→赶路落霞秘境｜42 开启远征｜43 远征界面入镜｜44 谨慎推进一步
            // 45 收手归返现实｜48 归返现实（尾段补镜头）｜（46 强制斩敌换幕 / 47 西漠终帧
            // 在 Reality 分支；48..51 尾段在 Sim 分支注入弹层/强制落幕补拍弹窗与继承画面）
            // （单发动作以 frame%120==0 门控：每格截图恰好触发一次并被同格截图捕获）
            if frame % 30 != 0 {
                return;
            }
            if *shots == 34 && frame % 120 == 0 {
                g.world.sel = crate::data::NODE_BONES;
                g.submenu = Some(crate::menu::Sub::MapGo(crate::data::NODE_BONES));
            } else if *shots == 35 && frame % 120 == 0 {
                g.submenu = None;
                // travel 只改 loc 不改 sel：显式归位防高亮残留（荒骨战场→青云宗）
                g.world.sel = crate::data::NODE_SECT;
                crate::world::travel(g, crate::data::NODE_SECT);
            } else if *shots == 36 && frame % 120 == 0 {
                crate::world::sect_join(g);
                crate::world::sect_quest(g);
            } else if *shots == 37 && frame % 120 == 0 {
                g.world.sel = crate::data::NODE_DONGFU; // 同型预防：赶路后 sel 同步
                crate::world::travel(g, crate::data::NODE_DONGFU);
            } else if *shots == 38 && frame % 120 == 0 {
                // 冒烟专用：补贴洞府扩建资源（正式玩法不由此入账）
                if let Some(l) = g.life.as_mut() {
                    l.stones += 200_000;
                }
                g.meta.sect_contrib += 500;
                g.world.dev = true;
            } else if *shots == 39 && frame % 120 == 0 {
                crate::world::dongfu_up(g, 0);
            } else if *shots == 40 && frame % 120 == 0 {
                crate::world::dongfu_up(g, 1);
            } else if *shots == 41 && frame % 120 == 0 {
                g.world.dev = false; // 收起经营覆盖层再赶路（真实节点点击有 !dev 门控，冒烟直调需手动复位）
                g.world.sel = crate::data::NODE_RUINS; // 同型预防：赶路后 sel 同步
                crate::world::travel(g, crate::data::NODE_RUINS);
            } else if *shots == 42 && frame % 120 == 0 {
                crate::world::exp_start(g);
            } else if *shots == 44 && frame % 120 == 0 {
                crate::world::exp_choose(g, 1); // 谨慎档：成功率+0.10，冒烟求稳
            } else if *shots == 45 && frame % 120 == 0 {
                crate::world::exp_quit(g);
                crate::world::close_world(g);
            } else if *shots == 48 && frame % 30 == 0 {
                // 尾段补镜头（发现③）：归返现实，交由 Reality 分支强开模拟
                crate::world::close_world(g);
            }
        }
    }
}
