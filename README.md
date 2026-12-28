# Haema

64-битная операционная система на микроядре. Бут на Hare, ядро на Rust, серверы на Blood. Загрузчик Limine.

![ci](https://github.com/mel0k1/Haema/actions/workflows/ci.yml/badge.svg)

## Что работает

- Загрузка Limine 12.12.0, бут-слой на Hare: GDT с TSS и IST, IDT с кодами ошибок, serial на 16550, APIC и IOAPIC вместо PIC, таймер PIT на 100 Гц
- Ядро на Rust, no_std: битмап-аллокатор фреймов, куча 64 МиБ, вытесняющий планировщик с квантами и полным фреймом контекста, IPC-ящики, клавиатура PS/2
- Ring 3 через syscall/sysret, capability-маски задач, загрузчик ELF64 из модулей Limine, 25 системных вызовов: файловые, IPC, klog, журнал, персистентность, сокеты
- Шесть программ юзерленда: vfsd (fat32 read/write + ramfs, дерево на virtio-диске), hello, klogd, kjournal, netd (эхо-сервер TCP), netc (клиент и ICMP-пинг)
- Сеть: драйвер e1000, smoltcp 0.12 в ядре, TCP listen/accept/connect, ICMP-пинг шлюза, IRQ-приём через IOAPIC
- WASM-песочница в ядре на wasmi: гость журнала на Rust и Blood-гость wasm32, два ABI (plain и handle)
- Персистентность на virtio-диске: второй бут восстанавливает дерево vfsd и снимок песочницы; таблицы страниц с первого дня загрузки свои (снапшот Limine-данных в ядре)
- Серверы на Blood в `servers/`: protocol, vfs, netd, devd, klogd. Пока библиотеки с тестами: `blood check` и `blood test --engine vm` из каталога `servers/`

| Слой | Язык | Что делает |
|------|------|------------|
| `boot/` | Hare | вход из Limine, GDT, IDT, serial, таблица проброски портов, сборка handoff |
| `kernel/` | Rust, no_std | память, планировщик, IPC, syscall, ELF, e1000 и smoltcp, wasmi, персистентность |
| `userland/` | Rust, no_std | vfsd, hello, klogd, kjournal, netd, netc |
| `servers/` | Blood | protocol, vfs, netd, devd, klogd как библиотеки с тестами |

## Сборка

Нужны: Rust со стабильным тулчейном и таргетом `x86_64-unknown-none`, Hare 0.26.0.1 (qbe и harec обязательны), xorriso и qemu-system-x86_64.

```
make kernel        ядро, получится build/haema-kernel.a
make boot          ядро с бут-слоем, build/haema.elf
make iso           загрузочный ISO с Limine
make run           запуск в QEMU, вывод COM1 в stdout
make clean         убрать артефакты
```

## CI

GitHub Actions, три задачи: сборка ядра; бут и ISO с двумя дымовыми тестами в QEMU (первый бут сохраняет состояние, второй восстанавливает, эхо через hostfwd); проверка и тесты Blood плюс хост-чек обоих wasm-гостей. Артефакты: `haema-kernel.a` и `haema.iso`.

## Документация

- [ARCHITECTURE.md](ARCHITECTURE.md) - как устроен бут, память, планировщик, IPC, сеть, песочница
- [ROADMAP.md](ROADMAP.md) - версии и что дальше
- [docs/SYSCALLS.md](docs/SYSCALLS.md) - ABI системных вызовов
- [docs/PKGS.md](docs/PKGS.md) - какие пакеты Blood берём

## Лицензия

MIT, текст в [LICENSE](LICENSE).
