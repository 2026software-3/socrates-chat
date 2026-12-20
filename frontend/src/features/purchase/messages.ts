import { defineMessages } from '@/i18n/define'

export const purchaseMessages = defineMessages({
  'zh-TW': {
    'parts.available': '可兌換',
    'parts.unavailable': '此部件已停止兌換。',
    'parts.changedPrice': '價格已變更為 {points} 點，目前點數不足。',
    'parts.balanceError': '無法讀取點數餘額。',
    'parts.success': '已使用 {points} 點解鎖「{part}」。',
    'parts.nav': '角色部件', 'parts.title': '兌換部件', 'parts.balance': '目前餘額：{points} 點',
    'parts.price': '{points} 點', 'parts.buy': '解鎖', 'parts.buying': '解鎖中…', 'parts.owned': '已擁有',
    'parts.disabled': '已停用', 'parts.empty': '目前沒有可兌換的部件。', 'parts.admin': '部件設定',
    'parts.adminEmpty': '目前沒有部件。', 'parts.priceLabel': '價格', 'parts.enabled': '啟用', 'parts.saved': '設定已儲存。',
  },
  en: {
    'parts.available': 'Available',
    'parts.unavailable': 'This part is no longer available to unlock.',
    'parts.changedPrice': 'The price changed to {points} points. You do not have enough points.',
    'parts.balanceError': 'Could not load your points balance.',
    'parts.success': 'You unlocked “{part}” for {points} points.',
    'parts.nav': 'Character parts', 'parts.title': 'Unlock parts', 'parts.balance': 'Balance: {points} points',
    'parts.price': '{points} points', 'parts.buy': 'Unlock', 'parts.buying': 'Unlocking…', 'parts.owned': 'Owned',
    'parts.disabled': 'Disabled', 'parts.empty': 'There are no parts available yet.', 'parts.admin': 'Part settings',
    'parts.adminEmpty': 'There are no parts yet.', 'parts.priceLabel': 'Price', 'parts.enabled': 'Enabled', 'parts.saved': 'Settings saved.',
  },
  es: {
    'parts.available': 'Disponible',
    'parts.unavailable': 'Esta pieza ya no se puede desbloquear.',
    'parts.changedPrice': 'El precio cambió a {points} puntos. No tienes suficientes puntos.',
    'parts.balanceError': 'No se pudo cargar tu saldo de puntos.',
    'parts.success': 'Desbloqueaste «{part}» por {points} puntos.',
    'parts.nav': 'Piezas del personaje', 'parts.title': 'Desbloquear piezas', 'parts.balance': 'Saldo: {points} puntos',
    'parts.price': '{points} puntos', 'parts.buy': 'Desbloquear', 'parts.buying': 'Desbloqueando…', 'parts.owned': 'Adquirida',
    'parts.disabled': 'Desactivada', 'parts.empty': 'Todavía no hay piezas disponibles.', 'parts.admin': 'Configuración de piezas',
    'parts.adminEmpty': 'Todavía no hay piezas.', 'parts.priceLabel': 'Precio', 'parts.enabled': 'Habilitada', 'parts.saved': 'Configuración guardada.',
  },
})
