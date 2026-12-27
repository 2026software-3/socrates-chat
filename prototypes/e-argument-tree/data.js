// 組員 2026-12-01 提供的範例，內容未改。
window.SAMPLE = {
 "topic_id": "T2",
 "title": "從「不應廢除死刑」轉為「暫緩執行、先建立配套與社會共識，但不立即廢除」",
 "nodes": [
  {
   "id": "T2-C0",
   "kind": "claim",
   "label": "應先暫緩執行死刑、建立配套與社會共識，但不立即廢除",
   "source_round": 14,
   "evidence": "所以現在是暫緩執行、先建立配套跟社會共識，但不要馬上廢除。",
   "parent": null,
   "relation": null,
   "origin": "user"
  },
  {
   "id": "T2-R1",
   "kind": "rebuttal",
   "label": "【已放棄】開場：反對廢除，罪大惡極者須判死以交代家屬",
   "source_round": 1,
   "evidence": "我覺得不應該廢除。有些人真的罪大惡極，像那種隨機殺人的，不判死刑對受害者家屬交代不過去。",
   "parent": "T2-C0",
   "relation": "attack",
   "origin": "user"
  },
  {
   "id": "T2-PR1",
   "kind": "precision",
   "label": "罪大惡極指殺多人、手段殘忍或故意殺害兒童",
   "source_round": 2,
   "evidence": "就是……殺很多人、手段很殘忍的那種吧。還有故意殺小孩的。",
   "parent": "T2-R1",
   "relation": "precision",
   "origin": "user"
  },
  {
   "id": "T2-P1",
   "kind": "premise",
   "label": "家屬失去親人，兇手卻能活著吃牢飯並不公平",
   "source_round": 3,
   "evidence": "因為他們失去家人啊，如果兇手還可以活著吃牢飯，換成是我也會覺得很不公平。",
   "parent": "T2-R1",
   "relation": "support",
   "origin": "user"
  },
  {
   "id": "T2-R2",
   "kind": "rebuttal",
   "label": "收回家屬交代說：被冤枉者家屬也是受國家所害的家屬",
   "source_round": 8,
   "evidence": "我一開始說死刑是對家屬的交代，其實不對，因為被冤枉的那邊也是家屬，而且他們是被國家害的。我收回剛剛那個講法，死刑不一定是在保護家屬。",
   "parent": "T2-P1",
   "relation": "attack",
   "origin": "user"
  },
  {
   "id": "T2-P2",
   "kind": "premise",
   "label": "死刑具有嚇阻作用，使人不敢犯罪",
   "source_round": 3,
   "evidence": "而且我覺得死刑也有嚇阻作用，讓人不敢犯。",
   "parent": "T2-R1",
   "relation": "support",
   "origin": "user"
  },
  {
   "id": "T2-R3",
   "kind": "rebuttal",
   "label": "本就想死、求判死刑的兇手不受死刑嚇阻",
   "source_round": 4,
   "evidence": "有些人好像本來就想死，像新聞上那個說想被判死刑的。對那種人應該就沒用吧。",
   "parent": "T2-P2",
   "relation": "attack",
   "origin": "user"
  },
  {
   "id": "T2-J1",
   "kind": "independent_judgment",
   "label": "嚇阻或許只對一般人有效，對此理由已不確定",
   "source_round": 5,
   "evidence": "可能對一般人有用，對那種極端的人就沒用。嚇阻這點我沒那麼確定了",
   "parent": "T2-P2",
   "relation": "reflect",
   "origin": "user"
  },
  {
   "id": "T2-B1",
   "kind": "boundary",
   "label": "【已放棄】只要證據很明確就可以判死刑",
   "source_round": 7,
   "evidence": "我本來想說，只要證據很明確就可以判啊。",
   "parent": "T2-R1",
   "relation": "qualify",
   "origin": "user"
  },
  {
   "id": "T2-R4",
   "kind": "rebuttal",
   "label": "江國慶案當時也被認為證據明確，此判準不成立",
   "source_round": 7,
   "evidence": "可是江國慶那時候大家應該也覺得證據很明確吧……所以這樣講好像不太成立。",
   "parent": "T2-B1",
   "relation": "attack",
   "origin": "user"
  },
  {
   "id": "T2-P3",
   "kind": "premise",
   "label": "江國慶案槍決後才平反，誤判執行無法挽回",
   "source_round": 6,
   "evidence": "江國慶是槍決之後才平反的對不對？那這樣真的沒辦法挽回。",
   "parent": "T2-C0",
   "relation": "support",
   "origin": "user"
  },
  {
   "id": "T2-B2",
   "kind": "boundary",
   "label": "當場被抓、有監視器畫面等案件仍可百分之百確定",
   "source_round": 9,
   "evidence": "我覺得還是有一些案子是百分之百確定的，像當場被抓、有監視器畫面那種。",
   "parent": "T2-P3",
   "relation": "qualify",
   "origin": "user"
  },
  {
   "id": "T2-J2",
   "kind": "independent_judgment",
   "label": "不知道如何確保每一件案子都同樣確定",
   "source_round": 9,
   "evidence": "只是我不知道要怎麼確保每一件都那麼確定。",
   "parent": "T2-B2",
   "relation": "reflect",
   "origin": "user"
  },
  {
   "id": "T2-P4",
   "kind": "premise",
   "label": "立即廢除恐引發反彈、選後翻案，須先經社會討論",
   "source_round": 11,
   "evidence": "大家一定會很反彈啊，搞不好下次選舉又改回來。我覺得這種事不能硬來，要社會先討論好才行。",
   "parent": "T2-C0",
   "relation": "support",
   "origin": "user"
  },
  {
   "id": "T2-P5",
   "kind": "premise",
   "label": "社會尚未準備好，替代配套也還沒有",
   "source_round": 12,
   "evidence": "因為社會還沒準備好，替代的配套也還沒有。",
   "parent": "T2-C0",
   "relation": "support",
   "origin": "user"
  },
  {
   "id": "T2-J3",
   "kind": "independent_judgment",
   "label": "終身監禁僅能部分回應家屬，且不確定台灣有無不得假釋",
   "source_round": 10,
   "evidence": "可能有一部分吧，至少他一輩子出不來。但我覺得很多家屬還是會覺得不夠，而且台灣好像沒有真的不得假釋？這個我不太清楚。",
   "parent": "T2-P5",
   "relation": "reflect",
   "origin": "user"
  },
  {
   "id": "T2-B3",
   "kind": "boundary",
   "label": "讓步：暫緩執行使死刑犯長期不知何時被執行",
   "source_round": 13,
   "evidence": "可能會吧，一直不知道哪天會被帶走。",
   "parent": "T2-C0",
   "relation": "qualify",
   "origin": "user"
  },
  {
   "id": "T2-P6",
   "kind": "premise",
   "label": "比起冤死，等待之苦可接受，且仍保有平反機會",
   "source_round": 13,
   "evidence": "但比起冤死，我覺得這個代價還算可以接受，至少還有機會平反。",
   "parent": "T2-C0",
   "relation": "support",
   "origin": "user"
  }
 ]
};
