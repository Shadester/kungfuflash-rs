; The C64 side of `kff term`: a remote screen and keyboard over USB.
; The host draws; this stores what it sends and reports key presses.
;
; Host to C64: records of length, address, data; length 0 ends a frame.
; Address 0 is a scroll: the data is the old row to show in each of the 25
; rows. The rows are copied to a second screen $4000 higher, which is shown at
; once and then changed by the rest of the frame. Addresses are always the first
; screen's.
; Address 1 is the border: the data is one byte, its colour.
; Address 2 shows the help, 3 does so with 40 columns, and 4 hides it. The data is
; one byte, its colours. It uses the second screen, so no scroll may come between.
; With bit 7 of the address set, length counts 8x8 cells and the data is two
; character codes for each: the left half, then the right half plus $80. The
; host stores the font for this at FONT, like any other data.
; C64 to host: 0 when a scroll or a frame is done, or $80 | modifiers, PETSCII.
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
FONT    = $1000         ; a page for each of the 8 pixel rows, left | right
OTHER   = $40           ; high byte distance between the two screens
ROWS    = 25

dest    = $fb
length  = $fd
source  = $fe

start:
        sei
        lda #<ignore            ; RUN/STOP+RESTORE would leave this program
        sta NMINV
        lda #>ignore
        sta NMINV+1
        lda #$80
        sta RPTFLG
        sta MODE

        lda $dd00               ; show the first screen
        ora #3
        sta $dd00

        lda #0                  ; black, and clear $2000-$3fff
        sta screen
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
; Never wait to send here: the 6551 loses bytes that arrive meanwhile.
.ifdef ACIA
        lda ACIA_STATUS
        and #$10
        beq main
.else
        bit USB_STATUS
        bvc main
.endif
        lda key
        bne second
        jsr GETIN
        beq main
        sta key
        lda SHFLAG
        ora #$80
        jsr put
        jmp main
second: jsr put
        lda #0
        sta key
        jmp main

record:
        jsr get
        bne data
        jsr done                ; the frame is stored
        jmp main
data:   sta length
        jsr get
        sta dest
        jsr get
        beq far
        bmi text
        cmp #>FONT
        bcc screens             ; colours
        cmp #>BITMAP
        bcc store               ; there is only one font
screens:
        ora screen
store:  sta dest+1
        ldy #0
copy:
.ifdef ACIA
        jsr get
.else
        bit USB_STATUS          ; get, but inline: this loop sets the speed
        bpl copy
        lda USB_DATA
.endif
        sta (dest),y
        iny
        cpy length
        bne copy
        jmp main

far:    lda dest
        bne edge
        jmp scroll
edge:   cmp #2
        bcc :+
        jmp overlay
:       jsr get
        sta $d020
        jmp main

; Draw characters. The stores are changed for each cell, which never crosses a
; page, as cells are eight bytes.
text:   and #$7f
        ora screen
.repeat 8, i
        sta stores+8+9*i
.endrepeat
        clc
cell:
.ifdef ACIA
        jsr get
        tax
        jsr get
        tay
        clc
.else
        bit USB_STATUS
        bpl cell
        ldx USB_DATA
right:  bit USB_STATUS
        bpl right
        ldy USB_DATA
.endif
        lda dest                ; carry is clear here
.repeat 8, i
        sta stores+7+9*i
        adc #1
.endrepeat
        sta dest                ; carry is set if the next cell is in a new page
stores:
.repeat 8, i
        lda FONT+$100*i,x
        ora FONT+$100*i,y
        sta $ffff
.endrepeat
        bcs page
next:   dec length
        beq drawn
        jmp cell
drawn:  jmp main
page:
.repeat 8, i
        inc stores+8+9*i
.endrepeat
        clc
        bcc next

overlay:
        cmp #4
        bne help
        jsr get
        lda screen
        jsr show
        jmp main

; Draw the help on the screen not in use, and show it.
help:   lsr a                   ; carry: 40 columns
        ror narrow
        lda screen
        eor #OTHER
        sta hidden
        ora #>SCREEN
        ldx #4
        jsr area
        jsr get                 ; the colours
        jsr fill
        lda hidden
        ora #>BITMAP
        ldx #32
        jsr area
        lda #0
        jsr fill

        lda #<help_text
        sta source
        lda #>help_text
        sta source+1
        lda #0
line:   sta length
        tax
        lda bitmap_lo,x
        sta dest
        lda bitmap_hi,x
        ora hidden
        sta dest+1
half:   jsr letter
        bmi ended
        tax                     ; the left half
        bit narrow
        bmi same
        jsr letter
        bpl same
        lda #0                  ; the line ends in the middle of a cell
        dec source              ; so read its end again
        ldy source
        cpy #$ff
        bne same
        dec source+1
same:   ora #$80                ; the right half
        tay
.repeat 8, i
        lda FONT+$100*i,x
        ora FONT+$100*i,y
        pha
.endrepeat
        ldy #7
:       pla
        sta (dest),y
        dey
        bpl :-
        lda dest
        clc
        adc #8
        sta dest
        bcc :+
        inc dest+1
:       jmp half
ended:  lda (source),y          ; Y is 0
        beq shown
        lda length
        clc
        adc #1
        jmp line
shown:  lda hidden
        jsr show
        jmp main

; The next character code of the help, or $ff at the end of a line.
letter: ldy #0
        lda (source),y
        inc source
        bne :+
        inc source+1
:       sec
        sbc #$20
        bcs :+
        lda #$ff
:       rts

; Fill X pages with A, from the page set by `area`.
area:   sta dest+1
        ldy #0
        sty dest
        rts
fill:   sta (dest),y
        iny
        bne fill
        inc dest+1
        dex
        bne fill
        rts

; Show the screen A, 0 or OTHER, from below the picture on.
show:   tax
border: lda $d011
        bpl border
        lda $dd00
        ora #3
        cpx #0
        beq :+
        eor #1
:       sta $dd00
        rts

; Copy each row from the screen in use to the other one, and use that.
scroll: tay                     ; A is 0
order:  jsr get                 ; all of it first: copying is slow
        sta rows,y
        iny
        cpy #ROWS
        bne order

        lda screen
        eor #OTHER
        sta hidden
        ldy #0
row:    sty length
        lda bitmap_lo,y
        sta dest
        lda bitmap_hi,y
        ora hidden
        sta dest+1
        lda colours_lo,y
        sta colours+4
        lda colours_hi,y
        ora hidden
        sta colours+5
        lda rows,y
        tay
        lda bitmap_lo,y
        sta source
        lda bitmap_hi,y
        ora screen
        sta source+1
        lda colours_lo,y
        sta colours+1
        lda colours_hi,y
        ora screen
        sta colours+2

        ldx #0                  ; the addresses of the eight parts of a row
part:   lda source
        sta parts+1,x
        clc
        adc #40
        sta source
        lda source+1
        sta parts+2,x
        adc #0
        sta source+1
        lda dest
        sta parts+4,x
        clc
        adc #40
        sta dest
        lda dest+1
        sta parts+5,x
        adc #0
        sta dest+1
        txa
        clc
        adc #6
        tax
        cpx #48
        bne part

        ldx #39
parts:
.repeat 8
        lda $ffff,x
        sta $ffff,x
.endrepeat
colours:
        lda $ffff,x
        sta $ffff,x
        dex
        bpl parts

        ldy length
        iny
        cpy #ROWS
        beq copied
        jmp row

copied: lda hidden
        sta screen
        jsr show
        jsr done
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

; Send 0, but not between the two bytes of a key.
done:   lda key
        beq zero
        jsr put
        lda #0
        sta key
zero:                           ; and on to put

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

bitmap_lo:
.repeat ROWS, i
        .byte <(BITMAP + i * 320)
.endrepeat
bitmap_hi:
.repeat ROWS, i
        .byte >(BITMAP + i * 320)
.endrepeat
colours_lo:
.repeat ROWS, i
        .byte <(SCREEN + i * 40)
.endrepeat
colours_hi:
.repeat ROWS, i
        .byte >(SCREEN + i * 40)
.endrepeat

screen: .byte 0                 ; the one shown and changed: 0 or OTHER
hidden: .byte 0                 ; the other one, while copying
help_text:
        .incbin "help.txt"      ; ASCII, as the codes are
        .byte 0
narrow: .byte 0                 ; bit 7: 40 columns
key:    .byte 0                 ; still to send after its modifiers
rows:   .res ROWS
.assert * <= FONT, error, "the font would overwrite the end"
