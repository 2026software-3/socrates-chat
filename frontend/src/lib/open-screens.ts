/** 畫面已完成但還缺資料或功能的入口；負責的 Issue 完成後改成 true 並補回 e2e。 */
export const openScreens: Record<'achievements' | 'pointsHistory' | 'companion', boolean> = {
  achievements: false, // #94（API：#1000）
  pointsHistory: false, // #999
  companion: false, // #92
}
