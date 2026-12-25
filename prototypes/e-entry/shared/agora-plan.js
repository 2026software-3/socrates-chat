// 雅典阿哥拉的平面圖（提案十一）。尺寸和內頁側欄那張相同（220×150，北在上），約一格一公尺。
// 位置依西元前五世紀末的阿哥拉示意：西側由北到南是王者柱廊、宙斯柱廊、檔案館、圓堂，山丘上是赫菲斯托斯神殿，南邊是南柱廊。
export const AREAS = {
  south: { n: 'Α', name: '南柱廊', zh: '我的教室', la: 'ΝΟΤΙΑ ΣΤΟΑ', pin: [118, 132], d: '<rect x="79" y="125" width="78" height="14"/>' },
  tholos: { n: 'Β', name: '圓堂', zh: '個人練習', la: 'ΘΟΛΟΣ', pin: [58, 111], d: '<circle cx="58" cy="111" r="9.5"/>' },
  zeus: { n: 'Γ', name: '宙斯柱廊', zh: '我的對話', la: 'ΣΤΟΑ ΤΟΥ ΔΙΟΣ', pin: [61, 49], d: '<path d="M54.5 28h17.5v10h-5.5v22h5.5v10h-17.5z"/>' },
  heroes: { n: 'Δ', name: '名祖英雄碑', zh: '點數與任務', la: 'ΕΠΩΝΥΜΟΙ', pin: [84, 107], d: '<rect x="82" y="98" width="4" height="18"/>' },
  hephaistos: { n: 'Ε', name: '赫菲斯托斯神殿', zh: '我的蘇格拉底', la: 'ΗΦΑΙΣΤΕΙΟΝ', pin: [25, 60], d: '<rect x="10" y="52.5" width="30" height="15"/>' },
  metroon: { n: 'ΣΤ', name: '檔案館', zh: '個人檔案', la: 'ΜΗΤΡΩΟΝ', pin: [58, 86], d: '<rect x="47" y="75" width="22" height="22"/>' },
  basileios: { n: '', name: '王者柱廊', zh: '從這裡登入', la: 'ΣΤΟΑ ΒΑΣΙΛΕΙΟΣ', pin: [65.5, 15], d: '<rect x="60" y="5" width="11" height="20"/>' },
}
// 登入畫面指到建築時的說明：這個地方在系統裡提供什麼功能
const DOES = { south: '參加老師開的討論活動', tholos: '自己選題目，和 AI 練習討論', zeus: '繼續對話，回看學習總結', heroes: '完成任務，累積思辨點數', hephaistos: '用點數兌換蘇格拉底的部件', metroon: '查看學習統計，設定隱私', basileios: '從這裡登入' }
export const tagText = (k) => [AREAS[k].name, DOES[k]]

/** 淡色的部分：街區、彩繪柱廊、十二神祭壇 */
export const BLOCKS = ['M0 0h50v7H26v14H0z', 'M106 2.5h36v9h-36z', 'M152 0h68v8h-68z', 'M212 40h8v78h-8z', 'M94 27h9v9h-9z', 'M0 96h32v28H0z', 'M60 144h120v6H60z']
/** 泛雅典娜大道：從西北角斜穿到東南 */
export const WAY = 'M84 0 C 96 20, 112 40, 150 78 S 186 118, 202 138'
/** 山丘的等高線 */
export const HILL = ['M25 41C39 41 47 50 47 60S39 80 25 80S3 71 3 60S11 41 25 41z', 'M25 45C36 45 43.5 52 43.5 60S36 76 25 76S6.5 69 6.5 60S14 45 25 45z']
export const LABELS = [['ΑΓΟΡΑ', 97, 112, 8, 2, 0], ['ΔΡΟΜΟΣ', 165, 82, 6, 1.4, 47]]

/** 畫成地面貼圖（和羅馬版的 drawPlan 相同用法） */
export function drawAgora(ctx, s, { ink = '#000', soft = '#555', hatch = '#d8d8d8' } = {}) {
  ctx.save(); ctx.scale(s, s); ctx.lineJoin = 'round'; ctx.strokeStyle = ink; ctx.lineWidth = 0.35
  for (const d of BLOCKS) { const p = new Path2D(d); ctx.fillStyle = hatch; ctx.fill(p); ctx.save(); ctx.clip(p); ctx.lineWidth = 0.16; ctx.beginPath(); for (let i = -160; i < 380; i += 1.5) { ctx.moveTo(i, 0); ctx.lineTo(i + 150, 150) } ctx.stroke(); ctx.restore(); ctx.lineWidth = 0.35; ctx.stroke(p) }
  ctx.strokeStyle = soft; ctx.lineWidth = 0.3; for (const d of HILL) ctx.stroke(new Path2D(d))
  ctx.lineWidth = 0.6; ctx.setLineDash([2.5, 2]); ctx.stroke(new Path2D(WAY)); ctx.setLineDash([])
  ctx.fillStyle = soft; for (const [t, x, y, size, gap, a] of LABELS) { ctx.save(); ctx.translate(x, y); ctx.rotate(a * Math.PI / 180); ctx.font = `${size}px "Entry Greek"`; ctx.letterSpacing = `${gap}px`; ctx.fillText(t, 0, 0); ctx.restore() }
  ctx.restore()
}
