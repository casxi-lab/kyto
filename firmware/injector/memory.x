/* The memory of a Raspberry Pi Pico 2: 4 MiB of flash and the 512 KiB of
 * striped SRAM of the RP2350. */
MEMORY {
    FLASH : ORIGIN = 0x10000000, LENGTH = 4096K
    RAM   : ORIGIN = 0x20000000, LENGTH = 512K
}

/* The boot ROM looks for the image header in the first 4 KiB of the image, so
 * it follows the vector table. */
SECTIONS {
    .start_block : ALIGN(4)
    {
        KEEP(*(.start_block));
    } > FLASH
} INSERT AFTER .vector_table;

_stext = ALIGN(ADDR(.start_block) + SIZEOF(.start_block), ALIGNOF(.text));

/* The end of the image: everything in flash lies before it. */
SECTIONS {
    .flash_end : ALIGN(4)
    {
        __flash_binary_end = .;
    } > FLASH
} INSERT AFTER .gnu.sgstubs;
