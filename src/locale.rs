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
