; The C64 side of `kff term`: a remote screen and keyboard over USB.
; The host draws; this stores what it sends and reports key presses.
;
; Host to C64: records of length, address, data; length 0 ends a frame.
; C64 to host: 0 when a frame is stored, or $80 | modifiers, PETSCII.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ term.s -o term.prg && rm term.o
;
; Add --asm-define ACIA for a 6551 at $de00 instead, to test in VICE.

.ifdef ACIA
ACIA_DATA   = $de00
ACIA_STATUS = $de01     ; bit 3: byte received, bit 4: ready to send
ACIA_COMMAND = $de02
ACIA_CONTROL = $de03
.else
USB_STATUS  = $de09     ; bit 7: byte received, bit 6: ready to send
USB_DATA    = $de0a
.endif

SHFLAG  = $028d         ; SHIFT 1, Commodore 2, CTRL 4
RPTFLG  = $028a         ; $80: all keys repeat
MODE    = $0291         ; $80: SHIFT+Commodore keeps the character set
NMINV   = $0318
GETIN   = $ffe4

SCREEN  = $0400         ; colours in bitmap mode
BITMAP  = $2000

dest    = $fb
length  = $fd

start:
        sei
        lda #<ignore            ; RUN/STOP+RESTORE would leave this program
        sta NMINV
        lda #>ignore
        sta NMINV+1
        lda #$80
        sta RPTFLG
        sta MODE

        lda #0                  ; black, and clear $2000-$3fff
        sta $d020
        sta $d021
        sta dest
        lda #>BITMAP
        sta dest+1
        lda #0
        tay
        ldx #32
clear:  sta (dest),y
        iny
        bne clear
        inc dest+1
        dex
        bne clear

        lda #$f0                ; light grey on black
        ldx #0
paint:  sta SCREEN,x
        sta SCREEN+$100,x
        sta SCREEN+$200,x
        sta SCREEN+$2e8,x
        inx
        bne paint

        lda $d011
        ora #$20                ; bitmap mode
        sta $d011
        lda #$18                ; colours at $0400, bitmap at $2000
        sta $d018

.ifdef ACIA
        sta ACIA_STATUS         ; reset
        lda #$0b
        sta ACIA_COMMAND
        lda #$1c                ; 4800 baud: slow enough to survive the IRQ
        sta ACIA_CONTROL
.endif
        cli

        lda #0                  ; ready
        jsr put

main:
.ifdef ACIA
        lda ACIA_STATUS
        and #$08
        bne record
.else
        bit USB_STATUS
        bmi record
.endif
        jsr GETIN
        beq main
        tax
        lda SHFLAG
        ora #$80
        jsr put
        txa
        jsr put
        jmp main

record:
        jsr get
        bne data
        jsr put                 ; A is 0: the frame is stored
        jmp main
data:   sta length
        jsr get
        sta dest
        jsr get
        sta dest+1
        ldy #0
copy:   jsr get
        sta (dest),y
        iny
        cpy length
        bne copy
        jmp main

; Wait for a byte. Z is set if it is 0.
get:
.ifdef ACIA
        lda ACIA_STATUS
        and #$08
        beq get
        lda ACIA_DATA
.else
        bit USB_STATUS
        bpl get
        lda USB_DATA
.endif
        rts

; Send A. Keeps A and X.
put:
.ifdef ACIA
        pha
wait:   lda ACIA_STATUS
        and #$10
        beq wait
        pla
        sta ACIA_DATA
.else
        bit USB_STATUS
        bvc put
        sta USB_DATA
.endif
        rts

ignore: rti
