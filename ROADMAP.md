# Роадмап

Версии идут по нарастающей, каждая закрывает конкретные ограничения предыдущей. Список честный: то, чего нет в репозитории, здесь не заявлено как готовое.

## 0.1 - точка старта (готово)

- Boot через Limine 12.12.0: entry на ассемблере, freestanding-рантайм Hare без стандартной библиотеки
- GDT и IDT на Hare, заглушки 32 исключений с выводом номера вектора в serial
- Serial на 16550, таблица проброски портов
- Handoff-структура из десяти полей как единственная граница между Hare и Rust
- Ядро: аллокатор фреймов по карте памяти Limine, маппинг страниц через крейт x86_64, куча 4 МиБ
- Кооперативный планировщик с сохранением callee-saved регистров
- Синхронный IPC: кольцо на 64 слота, блокирующий recv, пробуждение отправителем
- Демо producer и consumer, дымовой тест в CI ждёт строку `demo complete` из COM1
- Серверы на Blood: protocol, vfs, netd, devd, 10 тестов под `blood check` и `blood test --engine vm`
- CI из трёх задач: ядро, бут и ISO с QEMU-тестом, Blood

## 0.2 - прерывания и честная память (готово, кроме APIC)

- Обработчики IRQ через PIC: ремап контроллера, EOI, разгрузка через виртуальный провод LAPIC (LVT0), таймер PIT на 100 Гц
- Вытесняющее планирование с квантами: переключение полного контекста из прерывания, кооперативный yield через программный вектор 0x40, единый формат фрейма для всех задач
- Битмап-аллокатор фреймов с возвратом, резервирование страниц таблиц и данных загрузчика обходом дерева от CR3
- Куча с освобождением: linked_list_allocator вместо bump, самотест аллок/освобождения при загрузке
- Расширить IDT: коды ошибок у исключений 8, 10..14, 17, 21, 29, 30, TSS с IST-стеком для double fault и NMI
- Драйвер клавиатуры PS/2 через таблицу grants, эхо ввода в serial-консоль ядра
- APIC и IOAPIC переносятся в 0.3 вместе с Ring 3

## 0.3 - пользовательский режим (готово ядро юзерленда, остальное в 0.4)

- Ring 3: страницы user, вход в ядро через syscall (syscall/sysret), per-CPU область под gs, канонизация GS MSR при переключении задач - готово
- Загрузчик ELF: образы из initrd через запрос Limine module, окна по 16 МиБ, NX для не-кодовых сегментов - готово
- Системные вызовы: open, read, write, close поверх IPC с capability-ручками, плюс yield, recv, send, exit, klog - готово
- Первый настоящий процесс: vfsd в юзерленде, ramfs с motd и консолью, клиент hello проходит файловый рейс через IPC и печатает содержимое файла в serial - готово
- Принуждение grants: capability-маски задач на файловые вызовы, klog и IPC - готово для syscalls; порты и MMIO остаются на 0.4
- APIC и IOAPIC вместо PIC: GSI1 (клавиатура) и GSI2 (PIT) маршрутизируются через IOAPIC, LINT0 замаскирован, виртуальный провод выключен, EOI только через LAPIC, PIC замаскирован целиком - готово
- WASM-песочница как экспериментальная среда для драйверов и парсеров: модуль wasm3 или wasmtime в no_std, решение принять по месту; bsqlite умеет freestanding-wasm32 со снимками, реестр в песочнице живёт как копия-снимок - не начато

## 0.4 - сеть и устройства

- Разобрать редкий тихий крэш первой загрузки (#SS/#GP(0x38)/тройной фолт, регистры в паттерне 0x50) - РЕШЕНО 2026-12-26 тремя фиксками: write_volatile в build_frame (элиминация нулей оптимизатором), @packed TSS (rsp0 смещался на 4 байта), Linux-конвенция селекторов (MSR_STAR[63:48] - база: sysret грузит CS=(base+16)|3, ставили 0x28 -> каждый sysret давал CS=0x3b за лимитом GDT; теперь база 0x23, user CS=0x33, SS/DS=0x2b, GDT slot5=data/slot6=code). Плюс cli первой инструкцией LSTAR (Ring0-окно syscall атомарно для таймера) и TSS res1 u64->u32 (ist1 лежал на 0x24). Спавн klogd включён: 20/20 прогонов green
- Реестр сервисов и таблица маршрутизации IPC: истина в bsqlite, горячий резолв в памяти через trie из pkg/ у anomalyco/blood
- klogd: кольцо ядра и syscall чтения (S_KLOG_READ) готовы, модуль в ISO, спавн ON (20/20 green после фикс-семейства выше); журнал klogd как Blood-сервер в servers/klogd: parse_line/emit_line/collect поверх pkg/log (Ring) и батчевый сброс в bsqlite (таблица journal, seq-идемпотентность, last_seq-возобновление после рестарта), deps через blood pkg add (.Blood, пин f3fc22cb v0.0.23) + package.lock; blood check зелёный, тесты 11/11 в VM, 4 FS/FS-часовых теста refuse в VM и идут нативным blood test в CI; ; КОНВЕЙЕР ЗАПОЛНЕН 2026-12-26(2): klogd (ELF) дренирует кольцо и шлёт батчи в kjournal (новая задача, ISO-модуль 3) по IPC - wire-формат 5-словных кадров (header [WIRE_BATCH, batch_no, total, n_data] + 32-байтовые data-кадры) описан в haema.protocol (Frame/Batch/lines_of + 3 теста), обе стороны буквальны совпадают; kjournal собирает батчи и пишет JSONL {"batch","idx","raw"} в /var/log/klog.jsonl через vfsd (новый KIND_APPEND, append-буфер 16KiB); JSONL-страховка на Blood-стороне: Journal.flush_backed повторно эмитит записи через std.Log - активный слой pkg/log File пишет JSONL (тест на MemFs); Journal.ingest_wire декодирует кадры в entries; ПОПУТНЫЙ ФИКС ЯДРА: vfs_roundtrip молча выбрасывал не-REPLY сообщения mailbox (терялись кадры под потоком klogd) - per-task pending-stash; yield_handler проверял "есть ли сообщение" через try_recv().is_some() - ВЫБРАСЫВАЛ кадр при гонке block/wake - теперь кадр уходит в stash; [const { None }; 64] давал Some(мусор) в хвосте массива - pending переписан на Copy-кольцо [Message; 64] + pending_len (мусор в хвосте безопасен). SMOKE: klogd: journal mailbox found, kjournal: log file open, kjournal: N lines into /var/log/klog.jsonl; 3/3 локальных прогона без fault'ов, batch 1 len 512 lines 27. ; КОНВЕЙЕР РАСШИРЕН 2026-12-26(3): (1) ТРАНЗАКЦИИ ЗАПИСЕЙ: protocol.blood получает WIRE_TX=0x7e1a_b1e7 (Frame.tx_header/run_tx, Rec, records_of key=value) + 2 теста; hello после boot-ok шлёт TX [event=boot-ok, app=hello] по IPC в kjournal (WHOIS+retry); kjournal различает batch/TX-кадры через CUR_TAG (кадры могут чередоваться в mailbox), пишет JSONL {kind:record,tx,key,val} и klogит record tx 1: 2 records; Blood-сторона: таблица records(tx,key,val) в prepare, Journal.apply_tx (INSERT + re-emit через std.Log с полями key/val) + тест на MemFs. (2) WASM-ПЕСОЧНИЦА В ЯДРЕ: wasmi 0.31.2 (no_std, kernel heap 4->16MiB) - гость wasm/journal (Rust->wasm32-unknown-unknown, 875 байт, БЕЗ импортов) хранит строки журнала со схемой bsqlite-таблицы (seq,level,source,message) в линейной памяти; экспорты journal_scratch/feed/rows/init/last_msg; ISO-модуль 4 (limine.conf), boot mod_table 4->8 слотов, kernel wasm.rs instantiate+zero memory+journal_init (no_std wasmi не применяет data-сегменты - память мусорная - обнуляем из ядра, счётчики ставит гость); S_JFEED=11 (CAP_KLOG): kjournal кормит песочницу строками klogd|msg и app|k=v; LOGGED-флаг: печать только первого непустого feed (иначе kernel-лог сам себя кормит в кольцо - 416к feed'ов за 40с); SMOKE: wasm: sandbox ready, wasm: +25 rows total 25, hello: record tx sent, kjournal: record tx 1: 2 records; 3/3 локальных прогона без fault'ов. Blood-freestanding для wasm32: таргет есть (docs/targets.md), но exe/cdylib требует wasm-ld (в песочнице нет; на CI clang есть - отдельный шаг позже). ; ХОДКА 2026-12-26(4): (1) ПЕРСИСТЕНТНОСТЬ ПЕСОЧНИЦЫ: гость получил journal_dump/journal_load (формат seq|level|src|msg), ядро S_JSNAP=12/S_JLOAD=13/S_JLAST=14 (CAP_KLOG); kjournal: restore при старте (когда vfsd даст персистентное дерево), после первого feed - снапшот в /var/log/journal.snapshot через vfsd + readback + reload (round-trip доказан в smоке: wasm snapshot 779 bytes / wasm reloaded rows 25), после первой TX - tail-read last_msg (wasm last: app|app=hello); vfsd: новый файл в таблице + KIND_SNAP-ветка (запись/чтение из SNAP_BUF); СИСТЕМНЫЙ БАГ НАЙДЕН: kernel memset (naked rep stosb) не клал val в AL - весь bss userland был МУСОР - statics-флаги ломали поток; исправлен (mov eax, esi). (2) BLOOD-ГОСТЬ НА CI: wasm/jguest - Blood-пакет на bsqlite+MemFs: @export с per-call provide, ffi: Ffi {symbols} в package.blood, entry формата haema.jguest.main; bsqlite СКОМПИЛИРОВАЛСЯ В WASM32 (5.7MB) - нужен BLOOD_CPU=-mno-simd128 (wasmi SIMD не держит), clang/wasm-ld (локально LLVM 17 tarball, на CI apt clang lld); ПЕРСИСТЕНТНОСТЬ КРОВ-ГОСТЯ между вызовами невозможна в текущей семантике: provide {MemFs} рождает свежий MemTree на вызов, std.hot.box не принимает линейный Database (Discard), MemoryVolume linear - RoadmapItem: std.rt.cell-хранилище или без-sqlite состояние; journal_roundtrip (feed+COUNT+last одним вызовом, упаковка added<<|count|lastlen) доказывает: реальный SQLite под wasmi в wasm32 вставляет и читает строки (wasmi host-check крейт wasm/check: оба гостя green: rust 2815B - полный контракт stateful; blood 5.7MB - roundtrip); КВЁРК: САМЫЙ ПЕРВЫЙ INSERT инстанса - Trap BoundsCheck (SQLite/Blood heap first-use), инстанс жив, последующие вызовы ok - warmup-вызов в чеке; last_msg контракт унифицирован src|msg, все экспорты i64. ; ХОДКА 2026-12-26(5): (1) ПЕРСИСТЕНТНЫЙ BLOOD-ГОСТЬ: journal state (строки seq|level|src|msg) в std.hot box — Blood's std.rt.cell-backed per-instance store; handle box'а НЕ хранится внутри инстанса (Blood не даёт user-statics, std.rt недоступен юзеру, const-handle дрейфует от layout) — journal_init ВОЗВРАЩАЕТ handle хосту, каждый экспорт принимает его первым u64 аргументом (kernel ABI: (handle, ptr, len)); kernel выбирает ABI по ненулевому возврату init (Handle/Plain enum), host-scratch fallback: plain-гости юзают journal_scratch, handle-гости получают 2 страницы через memory.grow (host-scratch fallback стал основным для blood); zeroing линейной памяти УДАЛЁН из загрузчика песочницы (blood data segments); СИСТЕМНЫЙ БАГ #2: kernel memmove (naked rep movsb) не был overlap-safe — UB портил кучу (linked_list_allocator 'Freed node aliases existing hole') на трансляции крупного модуля — fix: backward copy при dest>src; HEAP_PAGES 4096→16384. (2) SQLite-путь в wasm32-госте: восстановленная из байтов база + INSERT = BoundsCheck-трэп внутри bsqlite/MemFs (чтение restored ok, вставка в свежую ok) — вынесено в баг-лист; персистентный контракт реализован поверх box-строк (guest 23052B), kjournal smoke: wasm snapshot 779 bytes / reloaded rows 25 / last: app|app=hello — QEMU 3/3. (3) host-check: единый путь для обоих ABI (rust plain + blood handle), dump/load round-trip в обоих. ДАЛЬШЕ: bsqlite restore+INSERT трэп (llvm backtrace по wasm), blood-гость с sqlite после фикса, kjournal restore-при-старте на персистентном vfsd-деревеДАЛЬШЕ: персистентный blood-гость (cell-хранилище или MemoryVolume через cell-take), смок-строки snapshot/reload уже в ci greps, blood-гость в ядре (kernel wasm.rs host-scratch fallback если нет journal_scratch)
- netd в юзерленде: ARP, IPv4, ICMP поверх драйвера сетевой карты
- Драйвер e1000 или virtio-net, выбор по тому, что надёжнее работает в QEMU; FIB берём из `trie.IpTable`
- Упрощённый TCP с ретрансмиссией, замер на iperf-подобном тесте
- Диски: virtio-blk или nvme, блочный слой под VFS
- Файловая система на диске: сначала fat32 для простоты, потом своя журналируемая

## 0.5 - многоядерность

- Запрос MP у Limine, старт AP через trampoline-страницу
- Локальный APIC-таймер, per-CPU структуры через gs
- Блокировки без глобального спина: очереди на CPU, steal work
- Отладочный замер масштабирования на 2, 4 и 8 виртуальных CPU

## 1.0 - то, без чего нельзя называться системой

- Стабильный ABI системных вызовов с версионированием
- Портфель драйверов, достаточный для работы на реальном железе без QEMU
- Самосборка: Haema собирает Haema из исходников, Hare-часть компилируется под Haema
- Документация по всем syscall-ам и по формату capability
- Инсталлятор образа на диск с загрузчиком Limine

## Риски, которые видно уже сейчас

- Компилятор Blood в пре-альфе: синтаксис меняется, серверы придётся переписывать под новые версии. Смягчение: серверы маленькие, проверка типов бесплатная, CI гоняет их при каждом пуше
- Freestanding Hare пока не покрыт официальными гарантиями: модуль rt описан в документации, но профиль bare-metal не входит в число поддерживаемых платформ. Смягчение: слой rt изолирован, его поверхность маленькая
- Связка Hare и Rust через архивы и линковый скрипт хрупкая к изменениям ABI крейтов. Смягчение: граница из десяти полей без типов сложнее u64

Готовые библиотеки на Blood берём из `pkg/` репозитория компилятора: реестр, индекс VFS и журнал на bsqlite, маршрутизация и FIB на trie, журнал на log. Полный разбор в [docs/PKGS.md](docs/PKGS.md).
