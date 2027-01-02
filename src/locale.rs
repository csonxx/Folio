pub const LANGS: [(&str, &str); 8] = [
    ("en", "English"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("th", "ไทย"),
    ("ru", "Русский"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
];

macro_rules! messages {
    ($($key:ident => [$($txt:literal),*];)*)=>{
        #[derive(Clone,Copy,PartialEq,Eq,Debug)]
        pub enum Msg{$($key),*}
        impl Msg{
            pub fn get(self,lang:usize)->&'static str{
                let row:[&str;8]=match self{$(Self::$key=>[$($txt),*]),*};
                row[lang.min(7)]
            }
        }
    }
}
messages! {
WrapLines=>["Word wrap","自动换行","自動換行","ตัดบรรทัด","Перенос строк","Ajustar líneas","Retour à la ligne","Zeilenumbruch"];
Numbers=>["Line numbers","行号","行號","หมายเลขบรรทัด","Номера строк","Números de línea","Numéros de ligne","Zeilennummern"];
Guides=>["Indent guides","缩进参考线","縮排參考線","เส้นเยื้อง","Линии отступов","Guías de sangría","Guides d’indentation","Einzugslinien"];
FormatSave=>["Format on save","保存时格式化","儲存時格式化","จัดรูปแบบเมื่อบันทึก","Форматировать при сохранении","Formatear al guardar","Formater à l’enregistrement","Beim Speichern formatieren"];
Reopen=>["Reopen closed tab","重新打开关闭的标签","重新開啟已關閉分頁","เปิดแท็บที่ปิดอีกครั้ง","Открыть закрытую вкладку","Reabrir pestaña cerrada","Rouvrir l’onglet fermé","Geschlossenen Tab öffnen"];
Retention=>["Local history · days (unencrypted)","本地历史 · 天数（未加密）","本機歷史 · 天數（未加密）","ประวัติในเครื่อง · วัน (ไม่เข้ารหัส)","Локальная история · дни (без шифрования)","Historial local · días (sin cifrar)","Historique local · jours (non chiffré)","Lokaler Verlauf · Tage (unverschlüsselt)"];
EditKeys=>["Edit shortcuts","编辑快捷键","編輯快捷鍵","แก้ไขคีย์ลัด","Изменить сочетания клавиш","Editar atajos","Modifier les raccourcis","Tastenkürzel bearbeiten"];
UnstageHunk=>["Unstage hunk at cursor","取消暂存当前改动块","取消暫存目前變更區塊","เลิกสเตจส่วนปัจจุบัน","Убрать блок из индекса","Quitar bloque del índice","Désindexer le bloc","Block aus Index entfernen"];
DraftPending=>["Backing up draft…","草稿写入中…","草稿寫入中…","กำลังสำรองฉบับร่าง…","Сохранение черновика…","Guardando borrador…","Sauvegarde du brouillon…","Entwurf wird gesichert…"];
DraftReady=>["Draft backed up","草稿已备份","草稿已備份","สำรองฉบับร่างแล้ว","Черновик сохранён","Borrador guardado","Brouillon sauvegardé","Entwurf gesichert"];
InterruptedBatch=>["Interrupted batch · Review disk state","批量保存中断，请检查磁盘状态","批次儲存中斷，請檢查磁碟狀態","การบันทึกถูกขัดจังหวะ โปรดตรวจสอบไฟล์","Сохранение прервано. Проверьте файлы","Guardado interrumpido. Revisa los archivos","Enregistrement interrompu. Vérifiez les fichiers","Speichern abgebrochen. Dateien prüfen"];
BatchStates=>["✓ Applied   − Original   ? Changed or missing","✓ 已写入   − 原版   ? 已变化或缺失","✓ 已寫入   − 原版   ? 已變更或遺失","✓ บันทึกแล้ว  − เดิม  ? เปลี่ยนหรือหายไป","✓ Записано  − Исходный  ? Изменён или удалён","✓ Aplicado  − Original  ? Cambiado o ausente","✓ Appliqué  − Original  ? Modifié ou absent","✓ Geschrieben  − Original  ? Geändert oder fehlt"];
OpenTabs=>["Open tabs","已打开","已開啟","แท็บที่เปิด","Открытые вкладки","Pestañas abiertas","Onglets ouverts","Offene Tabs"];
DirtyTabs=>["Unsaved tabs","未保存","未儲存","ยังไม่ได้บันทึก","Несохранённые","Sin guardar","Non enregistrés","Ungespeichert"];
SortLines=>["Sort selected lines","所选行排序","排序所選行","เรียงบรรทัดที่เลือก","Сортировать строки","Ordenar líneas seleccionadas","Trier les lignes sélectionnées","Markierte Zeilen sortieren"];
UniqueLines=>["Remove duplicate selected lines","所选行去重","移除重複行","ลบบรรทัดซ้ำ","Убрать дубликаты строк","Eliminar líneas duplicadas","Supprimer les doublons","Doppelte Zeilen entfernen"];
TrimLines=>["Trim trailing whitespace","清理行尾空白","清理行尾空白","ลบช่องว่างท้ายบรรทัด","Убрать пробелы в конце строк","Quitar espacios finales","Supprimer les espaces en fin de ligne","Leerzeichen am Zeilenende entfernen"];
Uppercase=>["Uppercase selection","选区转大写","轉為大寫","เปลี่ยนเป็นตัวพิมพ์ใหญ่","В верхний регистр","Convertir en mayúsculas","Passer en majuscules","In Großbuchstaben umwandeln"];
Lowercase=>["Lowercase selection","选区转小写","轉為小寫","เปลี่ยนเป็นตัวพิมพ์เล็ก","В нижний регистр","Convertir en minúsculas","Passer en minuscules","In Kleinbuchstaben umwandeln"];
SelectText=>["Select text first","请先选中文本","請先選取文字","เลือกข้อความก่อน","Сначала выделите текст","Selecciona texto primero","Sélectionnez du texte","Zuerst Text auswählen"];
StageHunk=>["Stage hunk at cursor","暂存光标处的改动块","暫存游標處的變更區塊","สเตจส่วนที่เคอร์เซอร์","Индексировать блок под курсором","Preparar bloque bajo el cursor","Indexer le bloc sous le curseur","Block am Cursor bereitstellen"];
CompareCurrent=>["Compare with editor","与编辑区对比","與編輯區比較","เทียบกับตัวแก้ไข","Сравнить с редактором","Comparar con el editor","Comparer avec l’éditeur","Mit Editor vergleichen"];
ClearHistory=>["Clear all local file history","清空所有本地文件历史","清空所有本機檔案歷史","ล้างประวัติไฟล์ทั้งหมดในเครื่อง","Удалить всю локальную историю файлов","Borrar todo el historial local de archivos","Effacer tout l’historique local des fichiers","Gesamten lokalen Dateiverlauf löschen"];
ToggleMark=>["Toggle bookmark","切换书签","切換書籤","สลับบุ๊กมาร์ก","Переключить закладку","Alternar marcador","Basculer le signet","Lesezeichen umschalten"];
Marks=>["Bookmarks","书签","書籤","บุ๊กมาร์ก","Закладки","Marcadores","Signets","Lesezeichen"];
EditTrail=>["Edit locations","编辑记录","編輯記錄","ตำแหน่งที่แก้ไข","Места правок","Ubicaciones editadas","Emplacements modifiés","Bearbeitungsorte"];
JumpTrail=>["Jump history","跳转记录","跳轉記錄","ประวัติการข้าม","История переходов","Historial de navegación","Historique de navigation","Sprungverlauf"];
Peek=>["Peek definition","预览定义","預覽定義","ดูตัวอย่างนิยาม","Просмотр определения","Vista previa de definición","Aperçu de la définition","Definition einsehen"];
SaveSet=>["Save tab group as…","标签组另存为…","分頁群組另存為…","บันทึกกลุ่มแท็บเป็น…","Сохранить группу вкладок…","Guardar grupo de pestañas…","Enregistrer le groupe d’onglets…","Tabgruppe speichern…"];
LoadSet=>["Open tab group","打开标签组","開啟分頁群組","เปิดกลุ่มแท็บ","Открыть группу вкладок","Abrir grupo de pestañas","Ouvrir un groupe d’onglets","Tabgruppe öffnen"];
DeleteSet=>["Forget tab group","移除标签组","移除分頁群組","ลืมกลุ่มแท็บ","Забыть группу вкладок","Olvidar grupo de pestañas","Oublier le groupe d’onglets","Tabgruppe entfernen"];
ImportText=>["Import UTF-16 or GBK copy","导入 UTF-16 或 GBK 副本","匯入 UTF-16 或 GBK 副本","นำเข้าสำเนา UTF-16 หรือ GBK","Импорт копии UTF-16 или GBK","Importar copia UTF-16 o GBK","Importer une copie UTF-16 ou GBK","UTF-16- oder GBK-Kopie importieren"];
LocalHistory=>["File history","文件历史","檔案歷史","ประวัติไฟล์","История файла","Historial del archivo","Historique du fichier","Dateiverlauf"];
AllHistory=>["Local history","本地历史","本機歷史","ประวัติในเครื่อง","Локальная история","Historial local","Historique local","Lokaler Verlauf"];
External=>["External changes","外部变更","外部變更","การเปลี่ยนแปลงภายนอก","Внешние изменения","Cambios externos","Modifications externes","Externe Änderungen"];
RemovedFile=>["Removed or moved","删除或移走","刪除或移動","ลบหรือย้าย","Удалён или перемещён","Eliminado o movido","Supprimé ou déplacé","Entfernt oder verschoben"];
OpenBefore=>["Open before as copy","另开旧版副本","另開舊版副本","เปิดสำเนาก่อนแก้","Открыть копию до","Abrir copia anterior","Copie avant","Vorherige Kopie"];
OpenAfter=>["Open after as copy","另开新版副本","另開新版副本","เปิดสำเนาหลังแก้","Открыть копию после","Abrir copia posterior","Copie après","Spätere Kopie"];
RestoreVersion=>["Restore to editor","恢复到编辑区","還原至編輯區","คืนค่าในตัวแก้ไข","Вернуть в редактор","Restaurar en editor","Restaurer dans l’éditeur","Im Editor wiederherstellen"];
RestoreBlock=>["Restore block at cursor","恢复光标处改动","還原游標處變更","คืนค่าบล็อกที่เคอร์เซอร์","Вернуть блок под курсором","Restaurar bloque actual","Restaurer le bloc actif","Block am Cursor wiederherstellen"];

Saving=>["Saving…","正在保存…","正在儲存…","กำลังบันทึก…","Сохранение…","Guardando…","Enregistrement…","Speichern…"];
DockSearch=>["Dock or expand search","停靠或展开搜索","停靠或展開搜尋","ยึดหรือขยายการค้นหา","Закрепить или раскрыть поиск","Acoplar o ampliar búsqueda","Ancrer ou agrandir la recherche","Suche andocken oder vergrößern"];
CompareDisk=>["Compare with disk","比较磁盘版本","比較磁碟版本","เทียบกับดิสก์","Сравнить с диском","Comparar con disco","Comparer au disque","Mit Datei vergleichen"];
Missing=>["File removed or moved · Your copy is still open","文件已删除或移走，当前内容仍保留","檔案已刪除或移走，仍保留目前內容","ไฟล์ถูกลบหรือย้าย ยังมีสำเนาอยู่","Файл удалён или перемещён. Копия открыта","Archivo eliminado o movido. La copia sigue abierta","Fichier supprimé ou déplacé. Copie ouverte","Datei gelöscht oder verschoben. Kopie geöffnet"];
SaveBatch=>["Save replacements","保存本批替换","儲存這批取代","บันทึกการแทนที่","Сохранить замены","Guardar reemplazos","Enregistrer les remplacements","Ersetzungen speichern"];
UndoBatch=>["Undo replacements","撤回本批替换","還原這批取代","เลิกทำการแทนที่","Отменить замены","Deshacer reemplazos","Annuler les remplacements","Ersetzungen rückgängig"];
ReplacePanel=>["Replace","替换","取代","แทนที่","Заменить","Reemplazar","Remplacer","Ersetzen"];
CloseOthers=>["Close other clean tabs","关闭其他未修改标签","關閉其他未修改分頁","ปิดแท็บอื่นที่ไม่แก้ไข","Закрыть другие без изменений","Cerrar otras sin cambios","Fermer les autres sans modifications","Andere unveränderte Tabs schließen"];
CloseRight=>["Close clean tabs to the right","关闭右侧未修改标签","關閉右側未修改分頁","ปิดแท็บด้านขวาที่ไม่แก้ไข","Закрыть справа без изменений","Cerrar sin cambios a la derecha","Fermer à droite sans modifications","Unveränderte Tabs rechts schließen"];
DiscardClose=>["Discard changes", "放弃修改", "放棄修改", "ละทิ้งการแก้ไข", "Отменить изменения", "Descartar cambios", "Abandonner les modifications", "Änderungen verwerfen"];
NextMatch=>["Next result", "下一条", "下一筆", "ผลถัดไป", "Далее", "Siguiente", "Suivant", "Weiter"];
PrevMatch=>["Previous result", "上一条", "上一筆", "ผลก่อนหน้า", "Назад", "Anterior", "Précédent", "Zurück"];

Scratch=>["Untitled", "未命名", "未命名", "ไม่มีชื่อ", "Без имени", "Sin título", "Sans titre", "Unbenannt"];
Recent=>["Recent files", "最近文件", "最近檔案", "ไฟล์ล่าสุด", "Недавние файлы", "Archivos recientes", "Fichiers récents", "Letzte Dateien"];
Projects=>["Recent projects", "最近项目", "最近專案", "โครงการล่าสุด", "Недавние проекты", "Proyectos recientes", "Projets récents", "Letzte Projekte"];
PinTab=>["Toggle pin", "固定或取消固定", "釘選或取消釘選", "ปักหมุดแท็บ", "Закрепить вкладку", "Fijar pestaña", "Épingler l’onglet", "Tab anheften"];
History=>["Search history", "搜索历史", "搜尋歷史", "ประวัติการค้นหา", "История поиска", "Historial", "Historique", "Suchverlauf"];
More=>["Load more", "加载更多", "載入更多", "โหลดเพิ่ม", "Показать ещё", "Cargar más", "Afficher plus", "Mehr laden"];
Review=>["Preview replacements", "预览替换", "預覽取代", "ดูตัวอย่าง", "Просмотр замен", "Ver reemplazos", "Aperçu des remplacements", "Ersetzungen prüfen"];
ApplyEdits=>["Apply replacements", "应用替换", "套用取代", "แทนที่", "Заменить", "Reemplazar", "Remplacer", "Ersetzen"];
Replacement=>["Replace with", "替换为", "取代為", "แทนที่ด้วย", "Заменить на", "Reemplazar por", "Remplacer par", "Ersetzen durch"];
CompleteWord=>["Complete identifier", "补全标识符", "補全識別字", "เติมคำ", "Дополнить слово", "Completar palabra", "Compléter le mot", "Wort ergänzen"];
FormatFile=>["Format document", "格式化文档", "格式化文件", "จัดรูปแบบ", "Форматировать", "Formatear", "Formater", "Formatieren"];
PrevPage=>["Previous page", "上一页", "上一頁", "ก่อนหน้า", "Назад", "Anterior", "Précédente", "Zurück"];
NextPage=>["Next page", "下一页", "下一頁", "ถัดไป", "Далее", "Siguiente", "Suivante", "Weiter"];
Possible=>["Possible definitions", "可能的定义", "可能的定義", "คำจำกัดความที่เป็นไปได้", "Возможные определения", "Definiciones posibles", "Définitions possibles", "Mögliche Definitionen"];
StageFile=>["Stage file", "暂存文件", "暫存檔案", "เพิ่มไฟล์", "Индексировать файл", "Preparar archivo", "Indexer le fichier", "Datei vormerken"];
UnstageFile=>["Unstage file", "取消暂存", "取消暫存", "ยกเลิก", "Убрать из индекса", "Despreparar archivo", "Désindexer le fichier", "Vormerkung aufheben"];
StagedDiff=>["Staged diff", "暂存差异", "暫存差異", "การเปลี่ยนแปลง", "Изменения в индексе", "Cambios preparados", "Diff indexé", "Vorgemerkte Änderungen"];
RunTest=>["Run tests","运行测试","執行測試","เรียกใช้การทดสอบ","Запустить тесты","Ejecutar pruebas","Lancer les tests","Tests ausführen"];
RunFile=>["Run file","运行文件","執行檔案","เรียกใช้ไฟล์","Запустить файл","Ejecutar archivo","Exécuter le fichier","Datei ausführen"];
Rerun=>["Run again","重新运行","重新執行","เรียกใช้อีกครั้ง","Запустить снова","Volver a ejecutar","Relancer","Erneut ausführen"];
NewShell=>["New terminal", "新建终端", "新增終端機", "เทอร์มินัลใหม่", "Новый терминал", "Nueva terminal", "Nouveau terminal", "Neues Terminal"];
NextShell=>["Next terminal", "切换终端", "切換終端機", "เทอร์มินัลถัดไป", "Следующий терминал", "Terminal siguiente", "Terminal suivant", "Nächstes Terminal"];
Prefs=>["Open preferences", "打开偏好设置", "開啟偏好設定", "การตั้งค่า", "Настройки", "Preferencias", "Préférences", "Einstellungen"];
Actions=>["External tools", "外部工具", "外部工具", "เครื่องมือภายนอก", "Внешние инструменты", "Herramientas externas", "Outils externes", "Externe Werkzeuge"];
CycleTab=>["Recent tab", "切换最近标签", "切換最近標籤", "แท็บล่าสุด", "Последняя вкладка", "Pestaña reciente", "Onglet récent", "Letzter Tab"];

SearchPanel=>["Search","搜索","搜尋","ค้นหา","Поиск","Buscar","Rechercher","Suche"];
FileTab=>["Files","文件","檔案","ไฟล์","Файлы","Archivos","Fichiers","Dateien"];
SymbolTab=>["Symbols","符号","符號","สัญลักษณ์","Символы","Símbolos","Symboles","Symbole"];
ContentTab=>["Text","内容","內容","ข้อความ","Текст","Texto","Texte","Text"];
Functions=>["Functions","仅函数","僅函式","ฟังก์ชัน","Функции","Funciones","Fonctions","Funktionen"];
OnDemand=>["On demand","按需加载","按需載入","ตามต้องการ","По запросу","Bajo demanda","À la demande","Bei Bedarf"];
FolderScope=>["Folder","目录","目錄","โฟลเดอร์","Папка","Carpeta","Dossier","Ordner"];
ModuleScope=>["Module","模块","模組","โมดูล","Модуль","Módulo","Module","Modul"];
RepoScope=>["Repository","仓库","儲存庫","คลังโค้ด","Репозиторий","Repositorio","Dépôt","Repository"];
AllProjects=>["All projects","全部项目","所有專案","ทุกโปรเจกต์","Все проекты","Todos los proyectos","Tous les projets","Alle Projekte"];
CaseSensitive=>["Match case","区分大小写","區分大小寫","ตรงตามตัวพิมพ์","Учитывать регистр","Distinguir mayúsculas","Respecter la casse","Groß-/Kleinschreibung"];
WholeWord=>["Whole word","全词匹配","全字比對","ทั้งคำ","Слово целиком","Palabra completa","Mot entier","Ganzes Wort"];
RegexMode=>["Regular expression","正则表达式","正規表示式","นิพจน์ปรกติ","Регулярное выражение","Expresión regular","Expression régulière","Regulärer Ausdruck"];
SearchHint=>["Type to search","输入搜索内容","輸入搜尋內容","พิมพ์เพื่อค้นหา","Введите запрос","Escribe para buscar","Saisir une recherche","Suchbegriff eingeben"];
Favorites=>["Favorites","收藏夹","收藏夾","รายการโปรด","Избранное","Favoritos","Favoris","Favoriten"];
Star=>["Add to favorites","添加到收藏夹","加入收藏夾","เพิ่มในรายการโปรด","В избранное","Añadir a favoritos","Ajouter aux favoris","Zu Favoriten hinzufügen"];
Unstar=>["Remove from favorites","取消收藏","移除收藏","ลบจากรายการโปรด","Убрать из избранного","Quitar de favoritos","Retirer des favoris","Aus Favoriten entfernen"];
NewFolder=>["New folder","新建文件夹","新增資料夾","โฟลเดอร์ใหม่","Новая папка","Nueva carpeta","Nouveau dossier","Neuer Ordner"];
Collapse=>["Collapse all","全部折叠","全部摺疊","ยุบทั้งหมด","Свернуть всё","Contraer todo","Tout réduire","Alle einklappen"];
Compact=>["Compact folders","紧凑目录","精簡資料夾","โฟลเดอร์แบบย่อ","Компактные папки","Carpetas compactas","Dossiers compacts","Kompakte Ordner"];
Rename=>["Rename","重命名","重新命名","เปลี่ยนชื่อ","Переименовать","Renombrar","Renommer","Umbenennen"];
CopyPath=>["Copy path","复制路径","複製路徑","คัดลอกพาธ","Копировать путь","Copiar ruta","Copier le chemin","Pfad kopieren"];
CopyRelative=>["Copy relative path","复制相对路径","複製相對路徑","คัดลอกพาธสัมพัทธ์","Копировать относительный путь","Copiar ruta relativa","Copier le chemin relatif","Relativen Pfad kopieren"];
Reveal=>["Show in file manager","在文件管理器中显示","在檔案管理員中顯示","แสดงในตัวจัดการไฟล์","Показать в проводнике","Mostrar en el explorador","Afficher dans le gestionnaire","Im Dateimanager anzeigen"];
Trash=>["Move to trash","移到废纸篓","移到垃圾桶","ย้ายไปถังขยะ","В корзину","Mover a la papelera","Mettre à la corbeille","In den Papierkorb"];
Cancel=>["Cancel","取消","取消","ยกเลิก","Отмена","Cancelar","Annuler","Abbrechen"];
Settings=>["Settings","设置","設定","การตั้งค่า","Настройки","Configuración","Paramètres","Einstellungen"];
InvalidName=>["Invalid name","名称无效","名稱無效","ชื่อไม่ถูกต้อง","Недопустимое имя","Nombre no válido","Nom incorrect","Ungültiger Name"];
Explorer=>["Explorer","资源管理器","檔案總管","ตัวสำรวจ","Проводник","Explorador","Explorateur","Explorer"];
Open=>["Open folder","打开文件夹","開啟資料夾","เปิดโฟลเดอร์","Открыть папку","Abrir carpeta","Ouvrir un dossier","Ordner öffnen"];
File=>["Open file","打开文件","開啟檔案","เปิดไฟล์","Открыть файл","Abrir archivo","Ouvrir un fichier","Datei öffnen"];
New=>["New file","新建文件","新增檔案","ไฟล์ใหม่","Новый файл","Nuevo archivo","Nouveau fichier","Neue Datei"];
Save=>["Save","保存","儲存","บันทึก","Сохранить","Guardar","Enregistrer","Speichern"];
Close=>["Close tab","关闭标签页","關閉分頁","ปิดแท็บ","Закрыть вкладку","Cerrar pestaña","Fermer l’onglet","Tab schließen"];
Files=>["Go to file","快速打开","快速開啟","ไปยังไฟล์","Перейти к файлу","Ir al archivo","Aller au fichier","Gehe zu Datei"];
Symbols=>["Project symbols","项目符号","專案符號","สัญลักษณ์โครงการ","Символы проекта","Símbolos del proyecto","Symboles du projet","Projektsymbole"];
Outline=>["Outline","文件大纲","檔案大綱","เค้าโครง","Структура","Esquema","Structure","Gliederung"];
Search=>["Search in files","全文搜索","全文搜尋","ค้นหาในไฟล์","Поиск по файлам","Buscar en archivos","Rechercher dans les fichiers","In Dateien suchen"];
Definition=>["Go to definition","跳转到定义","前往定義","ไปยังคำจำกัดความ","К определению","Ir a definición","Aller à la définition","Zur Definition"];
Refs=>["Possible references","可能的引用","可能的參照","จุดอ้างอิงที่เป็นไปได้","Возможные ссылки","Posibles referencias","Références possibles","Mögliche Verweise"];
Calls=>["Outgoing calls","调用的函数","呼叫的函式","ฟังก์ชันที่เรียก","Исходящие вызовы","Llamadas salientes","Appels sortants","Ausgehende Aufrufe"];
Imports=>["Imports","导入依赖","匯入相依項","การนำเข้า","Импорт","Importaciones","Imports","Importe"];
Back=>["Back","后退","返回","ย้อนกลับ","Назад","Atrás","Retour","Zurück"];
Forward=>["Forward","前进","前進","ไปข้างหน้า","Вперёд","Adelante","Avancer","Vorwärts"];
Language=>["Language","界面语言","介面語言","ภาษา","Язык","Idioma","Langue","Sprache"];
Commands=>["Commands","命令","命令","คำสั่ง","Команды","Comandos","Commandes","Befehle"];
Split=>["Split editor","分屏编辑","分割編輯器","แบ่งหน้าต่าง","Разделить редактор","Dividir editor","Scinder l’éditeur","Editor teilen"];
Worktrees=>["Open Git worktree","打开 Git 工作树","開啟 Git 工作樹","เปิด Git worktree","Рабочие деревья Git","Abrir árbol de trabajo","Ouvrir un arbre de travail","Git-Arbeitsbaum öffnen"];
Branches=>["Switch branch","切换分支","切換分支","สลับสาขา","Переключить ветку","Cambiar rama","Changer de branche","Branch wechseln"];
Restore=>["Restore current change from HEAD","从 HEAD 还原光标处改动","從 HEAD 還原游標處變更","คืนค่าจาก HEAD ที่เคอร์เซอร์","Восстановить блок из HEAD","Restaurar bloque de HEAD","Restaurer le bloc depuis HEAD","Block aus HEAD wiederherstellen"];
StopShell=>["Close terminal","关闭终端","關閉終端機","ปิดเทอร์มินัล","Закрыть терминал","Cerrar terminal","Fermer le terminal","Terminal schließen"];
Changes=>["Changes","更改","變更","การเปลี่ยนแปลง","Изменения","Cambios","Modifications","Änderungen"];
Diff=>["File diff","文件差异","檔案差異","เปรียบเทียบไฟล์","Разница файлов","Comparar archivo","Comparer le fichier","Dateivergleich"];
Blame=>["Line history","逐行历史","逐行歷史","ประวัติบรรทัด","Авторство строк","Historial de líneas","Historique des lignes","Zeilenverlauf"];
Indexing=>["Indexing…","正在索引…","建立索引中…","กำลังจัดทำดัชนี…","Индексация…","Indexando…","Indexation…","Indizierung…"];
Indexed=>["Indexed","已索引","已建立索引","จัดทำดัชนีแล้ว","Проиндексировано","Indexado","Indexé","Indiziert"];
Empty=>["No matches","无匹配项","沒有相符項目","ไม่พบผลลัพธ์","Нет совпадений","Sin resultados","Aucun résultat","Keine Treffer"];
Conflict=>["File changed on disk · Save a copy or reload","磁盘文件已变化，另存或重新加载","磁碟檔案已變更，另存或重新載入","ไฟล์เปลี่ยนบนดิสก์ บันทึกสำเนาหรือโหลดใหม่","Файл изменён на диске. Сохраните копию или перечитайте","Archivo modificado en disco. Guarda una copia o recarga","Fichier modifié sur le disque. Enregistrer une copie ou recharger","Datei extern geändert. Kopie speichern oder neu laden"];
SaveAs=>["Save a copy","另存副本","另存副本","บันทึกสำเนา","Сохранить копию","Guardar copia","Enregistrer une copie","Kopie speichern"];
Discard=>["Discard edits and reload","放弃修改并重新加载","捨棄修改並重新載入","ละทิ้งและโหลดใหม่","Отменить правки и перечитать","Descartar y recargar","Annuler et recharger","Verwerfen und neu laden"];
Unsaved=>["Unsaved changes","尚未保存修改","尚未儲存變更","ยังไม่ได้บันทึก","Есть несохранённые изменения","Cambios sin guardar","Modifications non enregistrées","Ungespeicherte Änderungen"];
Theme=>["Toggle theme","切换主题","切換佈景","สลับธีม","Сменить тему","Cambiar tema","Changer de thème","Design wechseln"];
Remove=>["Remove folder from workspace","移出工作区","移出工作區","เอาโฟลเดอร์ออก","Убрать папку из проекта","Quitar carpeta","Retirer le dossier","Ordner entfernen"];
Terminal=>["Open terminal","打开终端","開啟終端機","เปิดเทอร์มินัล","Открыть терминал","Abrir terminal","Ouvrir le terminal","Terminal öffnen"];
Precise=>["LSP definition","LSP 精确跳转","LSP 精確跳轉","นิยาม LSP","Определение LSP","Definición LSP","Définition LSP","LSP-Definition"];
Impl=>["LSP implementations","LSP 查找实现","LSP 尋找實作","การใช้งาน LSP","Реализации LSP","Implementaciones LSP","Implémentations LSP","LSP-Implementierungen"];
FindRefs=>["LSP references","LSP 查找引用","LSP 尋找參照","อ้างอิง LSP","Ссылки LSP","Referencias LSP","Références LSP","LSP-Verweise"];
Loading=>["Working…","处理中…","處理中…","กำลังดำเนินการ…","Обработка…","Procesando…","Traitement…","In Arbeit…"];
Error=>["Error","错误","錯誤","ข้อผิดพลาด","Ошибка","Error","Erreur","Fehler"];
Large=>["Preview only","仅预览","僅預覽","ดูตัวอย่างเท่านั้น","Только просмотр","Solo vista previa","Aperçu seul","Nur Vorschau"];
}
