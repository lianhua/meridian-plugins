# QQ 机器人通知

通过 QQ 官方机器人开放平台的 API，将 Meridian 通知发送到用户私聊或 QQ 群。

## 配置

1. 在 [QQ 开放平台](https://q.qq.com/)创建机器人，并在开发设置中取得 AppID 和 AppSecret。
2. 在插件设置里填写 AppID、AppSecret，以及目标类型（用户私聊或 QQ 群）。AppSecret 会保存到 Meridian 加密凭据库。
3. 填入目标用户或群的 OpenID。OpenID 需要从机器人收到的开放平台事件中获取；机器人还必须已获准在相应场景使用。
4. 点击「发送测试消息」确认配置。

该插件向 `bots.qq.com` 获取 access token，再向 `api.sgroup.qq.com` 发送文本消息。通知标题、主题和正文会组合为一条文本消息；图片海报地址不会作为图片发送。

QQ 开放平台的机器人可用范围、沙箱限制和用户主动消息窗口由 QQ 平台控制。插件无法替代平台侧的机器人配置或获取目标 OpenID。
