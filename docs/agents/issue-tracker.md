# 议题跟踪器

本项目在 [Nanobug-Editor/nanobug-v2](https://github.com/Nanobug-Editor/nanobug-v2/issues) 使用 GitHub Issues。发布前核对当前仓库的远程地址和目标仓库。优先用已连接的 GitHub 工具，可用 GitHub CLI 或 API 补充缺少的操作。

## 跟踪约定

- 规格和工单分别创建 Issue。检索已有议题时核对状态、正文、标签和评论，避免重复发布。可执行的规格和工单使用 `ready-for-agent`。
- 工单关联为规格的子议题。用原生阻塞关系记录先决条件，API 使用数字数据库 ID。仅当平台不支持时，在子项正文开头分别写入 `Part of #编号` 和 `Blocked by: #编号`。
- 从未关闭、没有开放阻塞项的工单中选择工作，按真实依赖并行推进。完成后先评论交付结果、验证证据和剩余限制，再关闭达标的工单。尚未验证的验收项保留开放。
- 默认不把 PR 作为请求入口。是否提交、推送代码或发布 PR 依用户授权决定。
