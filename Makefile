CARGO ?= cargo
TARGET := x86_64-unknown-none
BUILD := build
KERNEL_A := $(BUILD)/haema-kernel.a
ELF := $(BUILD)/haema.elf
ISO := $(BUILD)/haema.iso
LIMINE_VERSION := 12.12.0
LIMINE_DIR := $(BUILD)/limine
QEMU ?= qemu-system-x86_64

.PHONY: all kernel boot userland wasm iso run persist clean

all: iso

kernel:
	@(cd kernel && $(CARGO) build --release --target $(TARGET))
	@mkdir -p $(BUILD)
	@cp kernel/target/$(TARGET)/release/libhaema_kernel.a $(KERNEL_A)

boot: kernel
	@cp $(KERNEL_A) boot/libhaema_kernel.a
	@rm -rf boot/kobjs boot/kobjs.sc
	@mkdir -p boot/kobjs
	@cd boot/kobjs && ar x ../libhaema_kernel.a
	@cd boot && for o in kobjs/*.o; do echo "INPUT($$PWD/$$o)" >> kobjs.sc; done
	@rm -rf $(HOME)/.cache/hare
	@cd boot && HAREPATH=. hare build -F -R -o ../$(ELF) main.ha

userland:
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-vfsd.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/vfsd/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-hello.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/hello/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-klogd.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/klogd/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-kjournal.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/kjournal/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-netc.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/netc/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-netd.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/netd/Cargo.toml
	@RUSTFLAGS="-C link-arg=-T$(CURDIR)/userland/link-crash.ld -C relocation-model=static" $(CARGO) build --release --target $(TARGET) --manifest-path userland/crash/Cargo.toml

wasm:
	@$(CARGO) build --release --target wasm32-unknown-unknown --manifest-path wasm/journal/Cargo.toml
	@mkdir -p $(BUILD)
	@cp wasm/journal/target/wasm32-unknown-unknown/release/journal.wasm $(BUILD)/journal.wasm
	@if [ "$(BLOOD_GUEST)" = "1" ]; then \
		( cd wasm/jguest && BLOOD_CPU=-mno-simd128 blood build haema.jguest.main --target wasm32 --emit cdylib -o ../../$(BUILD)/journal.wasm ) && \
		echo "guest: blood (persistent, handle-ABI)"; \
	else \
		echo "guest: rust (default)"; \
	fi

iso: boot userland wasm
	@mkdir -p $(LIMINE_DIR) $(BUILD)/iso-root/boot
	@test -f $(LIMINE_DIR)/limine-binary/limine-bios.sys || curl -sL https://github.com/Limine-Bootloader/Limine/releases/download/v$(LIMINE_VERSION)/limine-binary.tar.gz | tar -xz -C $(LIMINE_DIR)
	@test -f $(LIMINE_DIR)/limine || cc -O2 -o $(LIMINE_DIR)/limine $(LIMINE_DIR)/limine-binary/limine.c
	@cp $(ELF) $(BUILD)/iso-root/boot/kernel
	@cp userland/vfsd/target/$(TARGET)/release/vfsd $(BUILD)/iso-root/boot/vfsd
	@cp userland/hello/target/$(TARGET)/release/hello $(BUILD)/iso-root/boot/hello
	@cp userland/klogd/target/$(TARGET)/release/klogd $(BUILD)/iso-root/boot/klogd
	@cp userland/kjournal/target/$(TARGET)/release/kjournal $(BUILD)/iso-root/boot/kjournal
	@cp userland/netc/target/$(TARGET)/release/netc $(BUILD)/iso-root/boot/netc
	@cp userland/netd/target/$(TARGET)/release/netd $(BUILD)/iso-root/boot/netd
	@cp userland/crash/target/$(TARGET)/release/crash $(BUILD)/iso-root/boot/crash
	@cp $(BUILD)/journal.wasm $(BUILD)/iso-root/boot/journal.wasm
	@cp limine.conf $(BUILD)/iso-root/boot/limine.conf
	@cp $(LIMINE_DIR)/limine-binary/limine-bios.sys $(BUILD)/iso-root/
	@cp $(LIMINE_DIR)/limine-binary/limine-bios-cd.bin $(BUILD)/iso-root/
	@cp $(LIMINE_DIR)/limine-binary/limine-uefi-cd.bin $(BUILD)/iso-root/
	@xorriso -as mkisofs -b limine-bios-cd.bin -no-emul-boot -boot-load-size 4 -boot-info-table --efi-boot limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label $(BUILD)/iso-root -o $(ISO)
	@$(LIMINE_DIR)/limine bios-install $(ISO)

persist:
	@[ -f $(BUILD)/persist.img ] || dd if=/dev/zero of=$(BUILD)/persist.img bs=1M count=8
	@[ -f $(BUILD)/disk.img ] || { dd if=/dev/zero of=$(BUILD)/disk.img bs=1M count=16; python3 scripts/mkfat.py $(BUILD)/fs.img; dd if=$(BUILD)/fs.img of=$(BUILD)/disk.img bs=512 seek=16384 conv=notrunc; }

run: iso persist
	$(QEMU) -cpu qemu64,+pcid -smp 2 -machine q35,nvdimm=on -m 512M,slots=4,maxmem=1G -object memory-backend-file,id=pv,size=8M,mem-path=$(BUILD)/persist.img,share=on -device nvdimm,memdev=pv -drive if=none,id=hd0,format=raw,cache=writethrough,file=$(BUILD)/disk.img -device virtio-blk-pci,drive=hd0,bus=pcie.0,addr=0x10,disable-legacy=on -cdrom $(ISO) -display none -serial stdio -nic user,model=e1000,hostfwd=tcp:127.0.0.1:1234-:1234

clean:
	rm -rf $(BUILD) boot/libhaema_kernel.a boot/kobjs boot/kobjs.sc kernel/target userland/vfsd/target userland/hello/target userland/kjournal/target userland/netc/target userland/netd/target userland/klogd/target userland/crash/target userland/haemalib/target wasm/journal/target

