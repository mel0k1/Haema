# Haema

64-битная ОС на микроядре. Бут на Hare, ядро на Rust, серверы на Blood. Загрузчик Limine.

![ci](https://github.com/mel0k1/Haema/actions/workflows/ci.yml/badge.svg)

## Что работает

- Бут на Hare: serial 16550, GDT с TSS и IST, IDT с кодами ошибок, тик от PIT на 100 Гц через IOAPIC
- Ядро на Rust, no_std: битмап-аллокатор, своя корневая таблица страниц, куча 64 МиБ, вытесняющий планировщик, IPC-кольца на 128 сообщений, реестр сервисов на trie, клавиатура PS/2
- Ring 3 через syscall/sysret, capability-маски, ELF-загрузчик, 29 системных вызовов; сбой в Ring 3 не роняет машину, задача пересобирается до трёх раз
- Юзерленд: vfsd (ramfs и fat32 с записью поверх virtio-blk), hello, klogd, kjournal (jsonl с тиками), netd (эхо TCP), netc (клиент и ICMP-пинг), crash для надзора
- Сеть: e1000 и smoltcp 0.12 в ядре, приём по IRQ через IOAPIC
- WASM-песочница в ядре на wasmi: гость на Rust и Blood-гость с bsqlite, два ABI
- Персистентность: virtio-диск (магия HMMP1001), фолбэк nvdimm; второй бут восстанавливает дерево vfsd и снимок песочницы
- Серверы на Blood в `servers/`: protocol, vfs, netd, devd, klogd как библиотеки с тестами (`blood check`, `blood test --engine vm`)

| Слой | Язык | Что делает |
|------|------|------------|
| `boot/` | Hare | вход из Limine, GDT, IDT, serial, handoff |
| `kernel/` | Rust, no_std | память, планировщик, IPC, syscall, ELF, e1000 и smoltcp, wasmi, персистентность |
| `userland/` | Rust, no_std | vfsd, hello, klogd, kjournal, netd, netc, crash |
| `servers/` | Blood | protocol, vfs, netd, devd, klogd как библиотеки с тестами |

## Сборка

Нужны Rust с таргетом `x86_64-unknown-none`, Hare 0.26.0.1 с qbe и harec, xorriso, qemu-system-x86_64.

```
make kernel   ядро, build/haema-kernel.a
make boot     ядро с бут-слоем, build/haema.elf
make iso      загрузочный ISO с Limine
make run      QEMU, COM1 в stdout
```

## CI

Три задачи: сборка ядра, бут и ISO с двумя дымовыми тестами в QEMU (сохранение и восстановление состояния, эхо через hostfwd), Blood: check и тесты серверов и обоих wasm-гостей. Артефакты: `haema-kernel.a`, `haema.iso`.

## Документация

- [ARCHITECTURE.md](ARCHITECTURE.md) - устройство
- [ROADMAP.md](ROADMAP.md) - версии и планы
- [docs/SYSCALLS.md](docs/SYSCALLS.md) - ABI системных вызовов
- [docs/PKGS.md](docs/PKGS.md) - пакеты Blood для серверов

## Лицензия

MIT, текст в [LICENSE](LICENSE).
