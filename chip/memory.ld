/* The Arm MPS2 board with a Cortex-M4 (AN386): 4 MB for the program and 4 MB for its variables. */
MEMORY {
  CODE (rx) : ORIGIN = 0x00000000, LENGTH = 4M
  DATA (rw) : ORIGIN = 0x20000000, LENGTH = 4M
}
SECTIONS {
  .text : { KEEP(*(.vectors)) *(.text*) *(.rodata*) } > CODE
  .bss (NOLOAD) : { *(.bss*) *(COMMON) } > DATA
  /* Nothing copies starting values into memory, so there must not be any. */
  .data : { *(.data*) } > DATA
  ASSERT(SIZEOF(.data) == 0, "a variable has a starting value")
  /DISCARD/ : { *(.ARM.*) }
  stack_top = ORIGIN(DATA) + LENGTH(DATA);
}
